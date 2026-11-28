use crate::device::select_device;
use crate::embedder::Embedder;
use crate::mock::MockEmbedder;
use crate::onnx_embedder::OnnxGemmaEmbedder;
use crate::qwen_embedder::CandleQwenEmbedder;
use async_trait::async_trait;
use candle_core::Device;
use oxide_core::error::Result;
use std::sync::Arc;

pub enum ModelSelection {
    Qwen3,
    Gemma300M,
    SmallBge,
}

#[derive(Clone)]
pub struct UnifiedEmbedder {
    inner: Arc<dyn Embedder>,
    model_name: String,
    dimension: usize,
    device: Device,
}

impl UnifiedEmbedder {
    pub fn new_offline() -> Self {
        Self::new_offline_with_device("auto")
    }

    pub fn new_offline_with_device(device_pref: &str) -> Self {
        let device = select_device(device_pref);
        #[cfg(feature = "small")]
        {
            tracing::info!("Compile-time 'small' feature active: using lightweight BGE-small / Gemma embedder");
            if let Ok(embedder) = OnnxGemmaEmbedder::load_default_with_device(device_pref) {
                return Self {
                    model_name: "embeddinggemma-300m".to_string(),
                    dimension: embedder.dimension(),
                    inner: Arc::new(embedder),
                    device,
                };
            }
            if let Ok(embedder) = crate::candle_embedder::CandleBertEmbedder::load_default_with_device(device_pref) {
                return Self {
                    model_name: "bge-small-en-v1.5".to_string(),
                    dimension: embedder.dimension(),
                    inner: Arc::new(embedder),
                    device,
                };
            }
        }

        // 1. Try Qwen3-0.6B primary high-accuracy model (1024-dim)
        match CandleQwenEmbedder::load_default_with_device(device_pref) {
            Ok(embedder) => {
                tracing::info!("Loaded primary high-accuracy Qwen3-Embedding-0.6B (1024-dim)");
                Self {
                    model_name: "qwen3-embedding-0.6b".to_string(),
                    dimension: embedder.dimension(),
                    inner: Arc::new(embedder),
                    device,
                }
            }
            Err(qwen_err) => {
                tracing::warn!("Qwen3 embedder failed to load ({qwen_err}). Falling back to EmbeddingGemma-300M (ONNX Q4, 768-dim)");
                // 2. Fall back to EmbeddingGemma-300M (208 MB ONNX Q4)
                match OnnxGemmaEmbedder::load_default_with_device(device_pref) {
                    Ok(embedder) => {
                        tracing::info!("Loaded fallback EmbeddingGemma-300M (768-dim)");
                        Self {
                            model_name: "embeddinggemma-300m".to_string(),
                            dimension: embedder.dimension(),
                            inner: Arc::new(embedder),
                            device,
                        }
                    }
                    Err(gemma_err) => {
                        tracing::warn!("EmbeddingGemma-300M failed to load ({gemma_err}). Falling back to BGE-small / MockEmbedder");
                        // 3. Fall back to BGE-small
                        if let Ok(embedder) = crate::candle_embedder::CandleBertEmbedder::load_default_with_device(device_pref) {
                            Self {
                                model_name: "bge-small-en-v1.5".to_string(),
                                dimension: embedder.dimension(),
                                inner: Arc::new(embedder),
                                device,
                            }
                        } else {
                            Self {
                                model_name: "mock-fallback".to_string(),
                                dimension: 1024,
                                inner: Arc::new(MockEmbedder::new(1024)),
                                device,
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    pub fn name(&self) -> &str {
        &self.model_name
    }

    pub fn dimension(&self) -> usize {
        self.dimension
    }
}

#[async_trait]
impl Embedder for UnifiedEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        self.inner.embed(text).await
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.inner.embed_batch(texts).await
    }

    fn dimension(&self) -> usize {
        self.dimension
    }
}
