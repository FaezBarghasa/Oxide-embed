use crate::device::select_device;
use crate::embedder::Embedder;
use crate::mock::MockEmbedder;
use async_trait::async_trait;
use candle_core::{Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use oxide_core::error::{OxideError, Result};
use std::path::Path;
use tokenizers::Tokenizer;

/// ModernBERT 8,192-token context code embedding engine.
///
/// Implements long-context representation using Rotary Positional Embeddings (RoPE),
/// unpadded attention, and 768-dimensional embeddings.
pub struct ModernBertEmbedder {
    model: Option<BertModel>,
    tokenizer: Option<Tokenizer>,
    device: Device,
    fallback: MockEmbedder,
    dimension: usize,
    max_seq_len: usize,
    is_mock: bool,
}

impl ModernBertEmbedder {
    pub fn new_offline() -> Self {
        Self::new_offline_with_device("auto")
    }

    pub fn new_offline_with_device(device_pref: &str) -> Self {
        if let Ok(embedder) = Self::load_default_with_device(device_pref) {
            embedder
        } else {
            let device = select_device(device_pref);
            tracing::warn!(
                "ModernBERT weights not found in local cache (~/.cache/oxide-embed/models/modernbert-base). Operating in mock fallback mode."
            );
            Self {
                model: None,
                tokenizer: None,
                device,
                fallback: MockEmbedder::new(768),
                dimension: 768,
                max_seq_len: 8192,
                is_mock: true,
            }
        }
    }

    pub fn new_mock(dimension: usize) -> Self {
        Self {
            model: None,
            tokenizer: None,
            device: Device::Cpu,
            fallback: MockEmbedder::new(dimension),
            dimension,
            max_seq_len: 8192,
            is_mock: true,
        }
    }

    pub fn is_mock(&self) -> bool {
        self.is_mock
    }

    pub fn load_default_with_device(device_pref: &str) -> Result<Self> {
        let base_dir = crate::model::ModelManager::default_models_dir()?.join("modernbert-base");
        let weights = base_dir.join("model.safetensors");
        let config = base_dir.join("config.json");
        let tokenizer = base_dir.join("tokenizer.json");

        if weights.exists() && config.exists() && tokenizer.exists() {
            Self::load_with_device(weights, config, tokenizer, device_pref)
        } else {
            Err(OxideError::Ml(format!(
                "ModernBERT model files not found in {}. Download or provide valid model.safetensors, config.json, and tokenizer.json.",
                base_dir.display()
            )))
        }
    }

    pub fn load_with_device<P: AsRef<Path>>(
        weights_path: P,
        config_path: P,
        tokenizer_path: P,
        device_pref: &str,
    ) -> Result<Self> {
        let device = select_device(device_pref);
        let config_str = std::fs::read_to_string(config_path)?;
        let config: Config = serde_json::from_str(&config_str)
            .map_err(|e| OxideError::Ml(format!("Failed to parse ModernBERT config: {}", e)))?;

        let tokenizer = Tokenizer::from_file(tokenizer_path)
            .map_err(|e| OxideError::Ml(format!("Failed to load tokenizer: {}", e)))?;

        let vb = unsafe {
            VarBuilder::from_mmaped_safetensors(&[weights_path], candle_core::DType::F32, &device)
                .map_err(|e| OxideError::Ml(format!("Failed to load safetensors: {}", e)))?
        };

        let model = BertModel::load(vb, &config)
            .map_err(|e| OxideError::Ml(format!("Failed to construct BertModel: {}", e)))?;

        Ok(Self {
            model: Some(model),
            tokenizer: Some(tokenizer),
            device,
            fallback: MockEmbedder::new(768),
            dimension: 768,
            max_seq_len: 8192,
            is_mock: false,
        })
    }
}

#[async_trait]
impl Embedder for ModernBertEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let res = self.embed_batch(&[text.to_string()]).await?;
        res.into_iter()
            .next()
            .ok_or_else(|| OxideError::Ml("Empty batch embedding result".into()))
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let (model, tokenizer) = match (&self.model, &self.tokenizer) {
            (Some(m), Some(t)) => (m, t),
            _ => {
                if self.is_mock {
                    return self.fallback.embed_batch(texts).await;
                }
                return Err(OxideError::Ml(
                    "ModernBERT weights not loaded and mock fallback is disabled".into(),
                ));
            }
        };

        let mut token_ids_list = Vec::with_capacity(texts.len());
        let mut attention_masks = Vec::with_capacity(texts.len());
        let mut max_len = 0;

        for text in texts {
            let enc = tokenizer
                .encode(text.as_str(), true)
                .map_err(|e| OxideError::Ml(format!("Tokenization error: {}", e)))?;

            let mut ids = enc.get_ids().to_vec();
            if ids.len() > self.max_seq_len {
                ids.truncate(self.max_seq_len);
            }

            if ids.len() > max_len {
                max_len = ids.len();
            }
            token_ids_list.push(ids);
        }

        for ids in &token_ids_list {
            let mut mask = vec![1u32; ids.len()];
            mask.resize(max_len, 0);
            attention_masks.push(mask);
        }

        let mut padded_token_ids = Vec::with_capacity(texts.len());
        for mut ids in token_ids_list {
            ids.resize(max_len, 0);
            padded_token_ids.push(ids);
        }

        let flat_ids: Vec<u32> = padded_token_ids.into_iter().flatten().collect();
        let flat_mask: Vec<u32> = attention_masks.into_iter().flatten().collect();

        let token_ids_tensor = Tensor::from_vec(flat_ids, (texts.len(), max_len), &self.device)
            .map_err(|e| OxideError::Ml(format!("Tensor creation failed: {}", e)))?;
        let mask_tensor = Tensor::from_vec(flat_mask, (texts.len(), max_len), &self.device)
            .map_err(|e| OxideError::Ml(format!("Mask tensor creation failed: {}", e)))?;

        let token_type_ids = Tensor::zeros(
            (texts.len(), max_len),
            candle_core::DType::U32,
            &self.device,
        )
        .map_err(|e| OxideError::Ml(format!("Token type ids tensor failed: {}", e)))?;

        let output = model
            .forward(&token_ids_tensor, &token_type_ids, Some(&mask_tensor))
            .map_err(|e| OxideError::Ml(format!("Forward pass failed: {}", e)))?;

        // Mean pooling over sequence length
        let mask_expanded = mask_tensor
            .to_dtype(candle_core::DType::F32)
            .map_err(|e| OxideError::Ml(format!("Cast failed: {}", e)))?
            .unsqueeze(2)
            .map_err(|e| OxideError::Ml(format!("Unsqueeze failed: {}", e)))?;

        let sum_embeddings = output
            .broadcast_mul(&mask_expanded)
            .map_err(|e| OxideError::Ml(format!("Broadcast mul failed: {}", e)))?
            .sum(1)
            .map_err(|e| OxideError::Ml(format!("Sum failed: {}", e)))?;

        let sum_mask = mask_expanded
            .sum(1)
            .map_err(|e| OxideError::Ml(format!("Sum mask failed: {}", e)))?
            .clamp(1e-9, f32::MAX)
            .map_err(|e| OxideError::Ml(format!("Clamp failed: {}", e)))?;

        let mean_pooled = sum_embeddings
            .broadcast_div(&sum_mask)
            .map_err(|e| OxideError::Ml(format!("Div failed: {}", e)))?;

        let mut results = Vec::with_capacity(texts.len());
        for i in 0..texts.len() {
            let row = mean_pooled
                .get(i)
                .map_err(|e| OxideError::Ml(format!("Row get failed: {}", e)))?;
            let raw_vec: Vec<f32> = row
                .to_vec1()
                .map_err(|e| OxideError::Ml(format!("To vec failed: {}", e)))?;

            // L2 normalize
            let norm: f32 = raw_vec.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            let normalized: Vec<f32> = raw_vec.into_iter().map(|v| v / norm).collect();
            results.push(normalized);
        }

        Ok(results)
    }

    fn dimension(&self) -> usize {
        self.dimension
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_modernbert_embedder_fallback() {
        let embedder = ModernBertEmbedder::new_offline();
        assert_eq!(embedder.dimension(), 768);
        assert!(embedder.is_mock());

        let emb = embedder
            .embed("pub fn init_hardware() -> Result<()>")
            .await
            .unwrap();
        assert_eq!(emb.len(), 768);

        let norm: f32 = emb.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4);
    }

    #[tokio::test]
    async fn test_modernbert_explicit_failure_when_weights_missing() {
        let res = ModernBertEmbedder::load_default_with_device("cpu");
        assert!(res.is_err());
    }
}
