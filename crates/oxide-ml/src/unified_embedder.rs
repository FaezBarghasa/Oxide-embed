use crate::device::select_device;
use crate::embedder::Embedder;
use crate::mock::MockEmbedder;
use crate::onnx_embedder::OnnxGemmaEmbedder;
use crate::qwen_embedder::CandleQwenEmbedder;
use async_trait::async_trait;
use candle_core::Device;
use oxide_core::error::Result;
use std::sync::{Arc, RwLock};

pub enum ModelSelection {
    Qwen3,
    Gemma300M,
    SmallBge,
}

struct UnifiedBackend {
    embedder: Arc<dyn Embedder>,
    model_name: String,
    dimension: usize,
}

#[derive(Clone)]
pub struct UnifiedEmbedder {
    backend: Arc<RwLock<UnifiedBackend>>,
    device: Device,
    device_pref: String,
}

impl UnifiedEmbedder {
    pub fn new_offline() -> Self {
        Self::new_offline_with_device("auto")
    }

    fn load_fallback_backend(device_pref: &str) -> UnifiedBackend {
        match OnnxGemmaEmbedder::load_default_with_device(device_pref) {
            Ok(embedder) => {
                let dimension = embedder.dimension();
                let model_name = embedder.model_name().to_string();
                tracing::info!("Loaded fallback {model_name} ({dimension}-dim)");
                UnifiedBackend {
                    embedder: Arc::new(embedder),
                    model_name,
                    dimension,
                }
            }
            Err(gemma_err) => {
                tracing::warn!(
                    "EmbeddingGemma-300M failed to load ({gemma_err}). Falling back to BGE-small / MockEmbedder"
                );
                if let Ok(embedder) =
                    crate::candle_embedder::CandleBertEmbedder::load_default_with_device(
                        device_pref,
                    )
                {
                    let dimension = embedder.dimension();
                    UnifiedBackend {
                        embedder: Arc::new(embedder),
                        model_name: "bge-small-en-v1.5".to_string(),
                        dimension,
                    }
                } else {
                    UnifiedBackend {
                        embedder: Arc::new(MockEmbedder::new(1024)),
                        model_name: "mock-fallback".to_string(),
                        dimension: 1024,
                    }
                }
            }
        }
    }

    pub fn new_offline_with_device(device_pref: &str) -> Self {
        let device = select_device(device_pref);
        #[cfg(feature = "small")]
        {
            tracing::info!(
                "Compile-time 'small' feature active: using lightweight Gemma / BGE-small embedder"
            );
            let backend = Self::load_fallback_backend(device_pref);
            return Self {
                backend: Arc::new(RwLock::new(backend)),
                device,
                device_pref: device_pref.to_string(),
            };
        }

        // 1. Try Qwen3-0.6B primary high-accuracy model (1024-dim)
        let backend = match CandleQwenEmbedder::load_default_with_resolved_device(device.clone()) {
            Ok(embedder) => {
                let dimension = embedder.dimension();
                tracing::info!(
                    "Loaded primary high-accuracy Qwen3-Embedding-0.6B ({dimension}-dim)"
                );
                UnifiedBackend {
                    embedder: Arc::new(embedder),
                    model_name: "qwen3-embedding-0.6b".to_string(),
                    dimension,
                }
            }
            Err(qwen_err) => {
                tracing::warn!(
                    "Qwen3 embedder failed to load ({qwen_err}). Falling back to EmbeddingGemma-300M (ONNX Q4, 768-dim)"
                );
                Self::load_fallback_backend(device_pref)
            }
        };

        Self {
            backend: Arc::new(RwLock::new(backend)),
            device,
            device_pref: device_pref.to_string(),
        }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn model_name(&self) -> String {
        self.backend
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .model_name
            .clone()
    }

    pub fn name(&self) -> String {
        self.model_name()
    }

    pub fn dimension(&self) -> usize {
        self.backend
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .dimension
    }
}

#[async_trait]
impl Embedder for UnifiedEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut res = self.embed_batch(&[text.to_string()]).await?;
        res.pop()
            .ok_or_else(|| oxide_core::error::OxideError::Ml("Empty embedding result".into()))
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let (embedder, model_name) = {
            let guard = self.backend.read().unwrap_or_else(|e| e.into_inner());
            (Arc::clone(&guard.embedder), guard.model_name.clone())
        };

        match embedder.embed_batch(texts).await {
            Ok(res) => Ok(res),
            Err(err)
                if model_name == "qwen3-embedding-0.6b"
                    && err.to_string().to_lowercase().contains("out of memory") =>
            {
                tracing::warn!(
                    "Qwen3 runtime CUDA/memory error ({err}); switching to EmbeddingGemma-300M fallback"
                );
                let fallback = Self::load_fallback_backend(&self.device_pref);
                let fallback_embedder = Arc::clone(&fallback.embedder);
                {
                    let mut guard = self.backend.write().unwrap_or_else(|e| e.into_inner());
                    *guard = fallback;
                }
                fallback_embedder.embed_batch(texts).await
            }
            Err(err) => Err(err),
        }
    }

    fn dimension(&self) -> usize {
        self.dimension()
    }
}
