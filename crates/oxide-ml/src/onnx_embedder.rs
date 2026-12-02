use crate::embedder::Embedder;
use async_trait::async_trait;
use ndarray::Array2;
use ort::session::Session;
use ort::value::Tensor;
use oxide_core::error::{OxideError, Result};
use std::path::Path;
use std::sync::Mutex;
use tokenizers::Tokenizer;

pub struct OnnxGemmaEmbedder {
    session: Mutex<Session>,
    tokenizer: Tokenizer,
    dimension: usize,
    model_name: String,
}

impl OnnxGemmaEmbedder {
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    pub fn load<P: AsRef<Path>>(model_path: P, tokenizer_path: P) -> Result<Self> {
        Self::load_with_device(model_path, tokenizer_path, "auto")
    }

    pub fn load_with_device<P: AsRef<Path>>(
        model_path: P,
        tokenizer_path: P,
        device_pref: &str,
    ) -> Result<Self> {
        Self::load_with_device_and_name(model_path, tokenizer_path, device_pref, "embeddinggemma-2")
    }

    pub fn load_with_device_and_name<P: AsRef<Path>>(
        model_path: P,
        tokenizer_path: P,
        device_pref: &str,
        model_name: &str,
    ) -> Result<Self> {
        let tokenizer = Tokenizer::from_file(tokenizer_path.as_ref())
            .map_err(|e| OxideError::Ml(format!("Failed to load Gemma tokenizer: {e}")))?;

        let mut builder = Session::builder()
            .map_err(|e| OxideError::Ml(format!("Failed to create ONNX session builder: {e}")))?;

        let _pref = device_pref.trim().to_lowercase();
        #[cfg(feature = "cuda")]
        if _pref == "auto" || _pref.starts_with("cuda") || _pref == "gpu" {
            match builder.with_execution_providers([ort::ep::CUDA::default().build()]) {
                Ok(b) => builder = b,
                Err(err) => {
                    tracing::debug!("CUDA execution provider failed: {err}; using CPU fallback");
                    builder = Session::builder().map_err(|e| {
                        OxideError::Ml(format!("Failed to create ONNX session builder: {e}"))
                    })?;
                }
            }
        }
        #[cfg(feature = "rocm")]
        if pref == "auto" || pref == "rocm" {
            match builder.with_execution_providers([ort::ep::ROCm::default().build()]) {
                Ok(b) => builder = b,
                Err(err) => {
                    tracing::warn!("ROCm execution provider failed: {err}; using CPU fallback");
                    builder = Session::builder().map_err(|e| {
                        OxideError::Ml(format!("Failed to create ONNX session builder: {e}"))
                    })?;
                }
            }
        }
        #[cfg(feature = "metal")]
        if pref == "auto" || pref == "metal" {
            match builder.with_execution_providers([ort::ep::CoreML::default().build()]) {
                Ok(b) => builder = b,
                Err(err) => {
                    tracing::warn!("CoreML execution provider failed: {err}; using CPU fallback");
                    builder = Session::builder().map_err(|e| {
                        OxideError::Ml(format!("Failed to create ONNX session builder: {e}"))
                    })?;
                }
            }
        }

        let session = builder
            .commit_from_file(model_path.as_ref())
            .map_err(|e| OxideError::Ml(format!("Failed to load ONNX model: {e}")))?;

        Ok(Self {
            session: Mutex::new(session),
            tokenizer,
            dimension: 768,
            model_name: model_name.to_string(),
        })
    }

    pub fn load_default() -> Result<Self> {
        Self::load_default_with_device("auto")
    }

    pub fn load_default_with_device(device_pref: &str) -> Result<Self> {
        let models_dir = crate::model::ModelManager::default_models_dir()?;

        // Prefer EmbeddingGemma-2 (261 MB ONNX Q8) first, then fall back to EmbeddingGemma-300M (ONNX Q4)
        let gemma2_dir = models_dir.join("embeddinggemma-2");
        for fname in ["model_q8.onnx", "model_q4.onnx", "model.onnx"] {
            let model_path = gemma2_dir.join(fname);
            let tokenizer_path = gemma2_dir.join("tokenizer.json");
            if model_path.exists() && tokenizer_path.exists() {
                return Self::load_with_device_and_name(
                    model_path,
                    tokenizer_path,
                    device_pref,
                    "embeddinggemma-2",
                );
            }
        }

        let gemma300_dir = models_dir.join("embeddinggemma-300m");
        let model_path = gemma300_dir.join("model_q4.onnx");
        let tokenizer_path = gemma300_dir.join("tokenizer.json");

        if model_path.exists() && tokenizer_path.exists() {
            Self::load_with_device_and_name(
                model_path,
                tokenizer_path,
                device_pref,
                "embeddinggemma-300m",
            )
        } else {
            Err(OxideError::Ml(format!(
                "EmbeddingGemma-2 / EmbeddingGemma-300M ONNX model not found in {}",
                models_dir.display()
            )))
        }
    }
}

#[async_trait]
impl Embedder for OnnxGemmaEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| OxideError::Ml(format!("Tokenizer error: {e}")))?;

        let raw_ids = encoding.get_ids();
        let max_len = raw_ids.len().min(2048);
        let token_ids: Vec<i64> = raw_ids[..max_len].iter().map(|&id| id as i64).collect();
        let attention_mask: Vec<i64> = encoding.get_attention_mask()[..max_len]
            .iter()
            .map(|&m| m as i64)
            .collect();
        let seq_len = token_ids.len();

        let shape = [1, seq_len];
        let input_ids_array = Array2::from_shape_vec(shape, token_ids)
            .map_err(|e| OxideError::Ml(format!("Shape error for input_ids: {e}")))?;
        let mask_array = Array2::from_shape_vec(shape, attention_mask)
            .map_err(|e| OxideError::Ml(format!("Shape error for attention_mask: {e}")))?;

        let input_ids_tensor = Tensor::from_array(input_ids_array)
            .map_err(|e| OxideError::Ml(format!("Tensor conversion error: {e}")))?;
        let mask_tensor = Tensor::from_array(mask_array)
            .map_err(|e| OxideError::Ml(format!("Tensor conversion error: {e}")))?;

        let mut session = self
            .session
            .lock()
            .map_err(|_| OxideError::Ml("Failed to lock ONNX session".into()))?;

        let inputs = ort::inputs![
            "input_ids" => input_ids_tensor,
            "attention_mask" => mask_tensor,
        ];

        let outputs = session
            .run(inputs)
            .map_err(|e| OxideError::Ml(format!("ONNX run error: {e}")))?;

        // Output tensor name is typically "last_hidden_state" or index 0
        let (_name, output_tensor) = outputs
            .iter()
            .next()
            .ok_or_else(|| OxideError::Ml("No output tensor returned from ONNX".into()))?;

        let (shape, data) = output_tensor
            .try_extract_tensor::<f32>()
            .map_err(|e| OxideError::Ml(format!("Failed to extract output tensor: {e}")))?;

        let shape_slice: &[i64] = &shape[..];
        let hidden_dim = if shape_slice.len() == 3 {
            shape_slice[2] as usize
        } else {
            self.dimension
        };

        // Mean-pooling over token sequence
        let mut pooled = vec![0.0f32; hidden_dim];
        let num_tokens = seq_len.max(1);

        for t in 0..seq_len {
            for (h, slot) in pooled.iter_mut().enumerate().take(hidden_dim) {
                let idx = t * hidden_dim + h;
                if idx < data.len() {
                    *slot += data[idx];
                }
            }
        }
        for slot in &mut pooled {
            *slot /= num_tokens as f32;
        }

        // L2 Normalization
        let norm: f32 = pooled.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            Ok(pooled.into_iter().map(|x| x / norm).collect())
        } else {
            Ok(pooled)
        }
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        if texts.len() == 1 {
            return Ok(vec![self.embed(&texts[0]).await?]);
        }

        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|e| OxideError::Ml(format!("Tokenizer error: {e}")))?;

        let batch_size = encodings.len();
        let mut seq_lens = Vec::with_capacity(batch_size);
        let mut max_len = 1;
        for enc in &encodings {
            let l = enc.get_ids().len().clamp(1, 2048);
            seq_lens.push(l);
            max_len = max_len.max(l);
        }

        let mut token_ids = Vec::with_capacity(batch_size * max_len);
        let mut attention_mask = Vec::with_capacity(batch_size * max_len);
        for (enc, &len) in encodings.iter().zip(seq_lens.iter()) {
            let ids = enc.get_ids();
            let mask = enc.get_attention_mask();
            token_ids.extend(ids.iter().take(len).map(|&id| id as i64));
            attention_mask.extend(mask.iter().take(len).map(|&m| m as i64));
            if max_len > len {
                token_ids.extend(std::iter::repeat_n(0i64, max_len - len));
                attention_mask.extend(std::iter::repeat_n(0i64, max_len - len));
            }
        }

        let shape = [batch_size, max_len];
        let input_ids_array = Array2::from_shape_vec(shape, token_ids)
            .map_err(|e| OxideError::Ml(format!("Shape error for input_ids: {e}")))?;
        let mask_array = Array2::from_shape_vec(shape, attention_mask.clone())
            .map_err(|e| OxideError::Ml(format!("Shape error for attention_mask: {e}")))?;

        let input_ids_tensor = Tensor::from_array(input_ids_array)
            .map_err(|e| OxideError::Ml(format!("Tensor conversion error: {e}")))?;
        let mask_tensor = Tensor::from_array(mask_array)
            .map_err(|e| OxideError::Ml(format!("Tensor conversion error: {e}")))?;

        let mut session = self
            .session
            .lock()
            .map_err(|_| OxideError::Ml("Failed to lock ONNX session".into()))?;

        let inputs = ort::inputs![
            "input_ids" => input_ids_tensor,
            "attention_mask" => mask_tensor,
        ];

        let outputs = session
            .run(inputs)
            .map_err(|e| OxideError::Ml(format!("ONNX batch run error: {e}")))?;

        let (_name, output_tensor) = outputs
            .iter()
            .next()
            .ok_or_else(|| OxideError::Ml("No output tensor returned from ONNX".into()))?;

        let (out_shape, data) = output_tensor
            .try_extract_tensor::<f32>()
            .map_err(|e| OxideError::Ml(format!("Failed to extract output tensor: {e}")))?;

        let shape_slice: &[i64] = &out_shape[..];
        let hidden_dim = if shape_slice.len() == 3 {
            shape_slice[2] as usize
        } else {
            self.dimension
        };

        let mut results = Vec::with_capacity(batch_size);
        for b in 0..batch_size {
            let mut pooled = vec![0.0f32; hidden_dim];
            let mut valid_tokens = 0usize;
            for t in 0..max_len {
                if attention_mask[b * max_len + t] == 0 {
                    continue;
                }
                valid_tokens += 1;
                let base = (b * max_len + t) * hidden_dim;
                for (h, slot) in pooled.iter_mut().enumerate().take(hidden_dim) {
                    if let Some(&val) = data.get(base + h) {
                        *slot += val;
                    }
                }
            }
            let denom = valid_tokens.max(1) as f32;
            for slot in &mut pooled {
                *slot /= denom;
            }
            let norm: f32 = pooled.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                results.push(pooled.into_iter().map(|x| x / norm).collect());
            } else {
                results.push(pooled);
            }
        }
        Ok(results)
    }

    fn dimension(&self) -> usize {
        self.dimension
    }
}
