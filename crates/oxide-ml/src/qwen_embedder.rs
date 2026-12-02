use crate::device::select_device;
use crate::embedder::Embedder;
use async_trait::async_trait;
use candle_core::{Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::qwen3::{Config, Model};
use oxide_core::error::{OxideError, Result};
use std::path::Path;
use tokenizers::Tokenizer;

pub struct CandleQwenEmbedder {
    model: Model,
    tokenizer: Tokenizer,
    device: Device,
    dimension: usize,
}

impl CandleQwenEmbedder {
    pub fn load<P: AsRef<Path>>(
        weights_path: P,
        config_path: P,
        tokenizer_path: P,
    ) -> Result<Self> {
        Self::load_with_device(weights_path, config_path, tokenizer_path, "auto")
    }

    pub fn load_with_device<P: AsRef<Path>>(
        weights_path: P,
        config_path: P,
        tokenizer_path: P,
        device_pref: &str,
    ) -> Result<Self> {
        let device = select_device(device_pref);
        Self::load_with_resolved_device(weights_path, config_path, tokenizer_path, device)
    }

    pub fn load_with_resolved_device<P: AsRef<Path>>(
        weights_path: P,
        config_path: P,
        tokenizer_path: P,
        device: Device,
    ) -> Result<Self> {
        let config_str = std::fs::read_to_string(config_path.as_ref())
            .map_err(|e| OxideError::Ml(format!("Failed to read Qwen config: {e}")))?;
        let config: Config = serde_json::from_str(&config_str)
            .map_err(|e| OxideError::Ml(format!("Failed to parse Qwen config: {e}")))?;

        let tokenizer = Tokenizer::from_file(tokenizer_path.as_ref())
            .map_err(|e| OxideError::Ml(format!("Failed to load Qwen tokenizer: {e}")))?;

        // Use F32 for numerical stability in Candle Qwen3 attention/softmax (micro-batched to stay well under 3GB VRAM)
        let dtype = candle_core::DType::F32;

        let vb = unsafe {
            VarBuilder::from_mmaped_safetensors(&[weights_path.as_ref()], dtype, &device)
                .map_err(|e| OxideError::Ml(format!("Failed to load safetensors: {e}")))?
        };

        // qwen3::Model requests "model.embed_tokens.weight", etc., while safetensors stores "embed_tokens.weight".
        let vb = vb.rename_f(|name: &str| {
            name.strip_prefix("model.").unwrap_or(name).to_string()
        });

        let model = Model::new(&config, vb)
            .map_err(|e| OxideError::Ml(format!("Failed to construct Qwen model: {e}")))?;

        let dimension = config.hidden_size;

        Ok(Self {
            model,
            tokenizer,
            device,
            dimension,
        })
    }

    pub fn load_default() -> Result<Self> {
        Self::load_default_with_device("auto")
    }

    pub fn load_default_with_device(device_pref: &str) -> Result<Self> {
        let device = select_device(device_pref);
        Self::load_default_with_resolved_device(device)
    }

    pub fn load_default_with_resolved_device(device: Device) -> Result<Self> {
        let base_dir =
            crate::model::ModelManager::default_models_dir()?.join("qwen3-embedding-0.6b");
        let weights = base_dir.join("model.safetensors");
        let config = base_dir.join("config.json");
        let tokenizer = base_dir.join("tokenizer.json");

        if weights.exists() && config.exists() && tokenizer.exists() {
            Self::load_with_resolved_device(weights, config, tokenizer, device)
        } else {
            Err(OxideError::Ml(format!(
                "Qwen3-Embedding-0.6B model not found in {}",
                base_dir.display()
            )))
        }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    fn forward_micro_batch(
        &self,
        items: &[(usize, Vec<u32>)],
    ) -> Result<Vec<Vec<f32>>> {
        let batch_size = items.len();
        let max_seq_len = items.iter().map(|(_, ids)| ids.len()).max().unwrap_or(1);

        let mut all_ids = Vec::with_capacity(batch_size * max_seq_len);
        let mut mask_data = Vec::with_capacity(batch_size * max_seq_len);
        let mut counts = Vec::with_capacity(batch_size);

        for (_, ids) in items {
            let len = ids.len();
            all_ids.extend_from_slice(ids);
            mask_data.extend(std::iter::repeat_n(1.0f32, len));
            if max_seq_len > len {
                all_ids.extend(std::iter::repeat_n(0u32, max_seq_len - len));
                mask_data.extend(std::iter::repeat_n(0.0f32, max_seq_len - len));
            }
            counts.push(len as f32);
        }

        let input_ids = Tensor::from_vec(all_ids, (batch_size, max_seq_len), &self.device)
            .map_err(|e| OxideError::Ml(e.to_string()))?;

        // Clone base model (O(1) Arc weight handles, empty KV cache) so each forward starts clean and drops KV cache immediately
        let mut model = self.model.clone();
        let hidden = model
            .forward(&input_ids, 0)
            .map_err(|e| OxideError::Ml(format!("Qwen forward error: {e}")))?;
        drop(model);

        let hidden_f32 = hidden
            .to_dtype(candle_core::DType::F32)
            .map_err(|e| OxideError::Ml(e.to_string()))?;
        let mask = Tensor::from_vec(mask_data, (batch_size, max_seq_len, 1), &self.device)
            .map_err(|e| OxideError::Ml(e.to_string()))?;
        let counts_t = Tensor::from_vec(counts, (batch_size, 1), &self.device)
            .map_err(|e| OxideError::Ml(e.to_string()))?;

        // Masked mean-pooling + L2 normalization directly on compute device
        let summed = hidden_f32
            .broadcast_mul(&mask)
            .map_err(|e| OxideError::Ml(e.to_string()))?
            .sum(1)
            .map_err(|e| OxideError::Ml(e.to_string()))?;
        let pooled = summed
            .broadcast_div(&counts_t)
            .map_err(|e| OxideError::Ml(e.to_string()))?;
        let norm = pooled
            .sqr()
            .map_err(|e| OxideError::Ml(e.to_string()))?
            .sum_keepdim(1)
            .map_err(|e| OxideError::Ml(e.to_string()))?
            .sqrt()
            .map_err(|e| OxideError::Ml(e.to_string()))?
            .clamp(1e-12f32, f32::MAX)
            .map_err(|e| OxideError::Ml(e.to_string()))?;
        let normalized = pooled
            .broadcast_div(&norm)
            .map_err(|e| OxideError::Ml(e.to_string()))?;

        normalized
            .to_vec2::<f32>()
            .map_err(|e| OxideError::Ml(e.to_string()))
    }

    fn forward_with_oom_split(
        &self,
        items: &[(usize, Vec<u32>)],
    ) -> Result<Vec<Vec<f32>>> {
        match self.forward_micro_batch(items) {
            Ok(res) => Ok(res),
            Err(err) if items.len() > 1 && err.to_string().to_lowercase().contains("out of memory") => {
                let mid = items.len() / 2;
                let mut left = self.forward_with_oom_split(&items[..mid])?;
                let right = self.forward_with_oom_split(&items[mid..])?;
                left.extend(right);
                Ok(left)
            }
            Err(err) => Err(err),
        }
    }
}

#[async_trait]
impl Embedder for CandleQwenEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut results = self.embed_batch(&[text.to_string()]).await?;
        results
            .pop()
            .ok_or_else(|| OxideError::Ml("Empty embedding result".into()))
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|e| OxideError::Ml(format!("Qwen tokenizer error: {e}")))?;

        // Sort by token length to minimize padding waste in attention layers
        let mut indexed: Vec<(usize, Vec<u32>)> = encodings
            .into_iter()
            .enumerate()
            .map(|(i, enc)| {
                let ids = enc.get_ids();
                let len = ids.len().clamp(1, 2048);
                let mut v = ids[..len].to_vec();
                if v.is_empty() {
                    v.push(0);
                }
                (i, v)
            })
            .collect();
        indexed.sort_unstable_by_key(|(_, ids)| ids.len());

        let (max_batch_tokens, max_micro_batch) = match self.device {
            Device::Cuda(_) | Device::Metal(_) => (6144usize, 24usize),
            Device::Cpu => (2048usize, 8usize),
        };

        let mut output = vec![Vec::new(); texts.len()];
        let mut start = 0;
        while start < indexed.len() {
            let mut end = start;
            let mut max_len = 0usize;
            while end < indexed.len() && (end - start) < max_micro_batch {
                let candidate_max = max_len.max(indexed[end].1.len());
                let padded_tokens = candidate_max * (end - start + 1);
                if end > start && padded_tokens > max_batch_tokens {
                    break;
                }
                max_len = candidate_max;
                end += 1;
            }

            let slice = &indexed[start..end];
            let embs = self.forward_with_oom_split(slice)?;
            for ((orig_idx, _), emb) in slice.iter().zip(embs.into_iter()) {
                output[*orig_idx] = emb;
            }
            start = end;
        }

        Ok(output)
    }

    fn dimension(&self) -> usize {
        self.dimension
    }
}
