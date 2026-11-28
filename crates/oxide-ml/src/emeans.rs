use oxide_core::error::{OxideError, Result};
use serde::{Deserialize, Serialize};

/// Hyperparameter configuration for the e-means clustering algorithm (arXiv:2611.09501).
///
/// Implements exponential moving average (EMA) updates over cluster statistics,
/// dynamic dead-cluster revival, and dataset dimension scaling laws.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EMeansConfig {
    pub k: usize,
    pub batch_size: usize,
    pub max_epochs: usize,
    pub decay_rate: Option<f32>,
    pub dead_cluster_threshold: f32,
    pub revival_frequency: usize,
}

impl Default for EMeansConfig {
    fn default() -> Self {
        Self {
            k: 8,
            batch_size: 64,
            max_epochs: 3,
            decay_rate: None,
            dead_cluster_threshold: 1e-4,
            revival_frequency: 10,
        }
    }
}

impl EMeansConfig {
    pub fn new(k: usize) -> Self {
        Self {
            k: k.max(1),
            ..Default::default()
        }
    }

    /// Derives the optimal EMA decay rate gamma using the scaling law:
    /// gamma = 1 - exp(-lambda / batch_size)
    pub fn compute_decay_rate(&self, num_points: usize) -> f32 {
        if let Some(rate) = self.decay_rate {
            return rate.clamp(1e-4, 0.999);
        }
        let b = self.batch_size.max(1) as f32;
        let n = num_points.max(self.batch_size) as f32;
        let lambda = (self.k as f32 / n).clamp(0.01, 10.0);
        let gamma = 1.0 - (-lambda / b).exp();
        gamma.clamp(0.005, 0.25)
    }
}

/// Results of the e-means clustering run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EMeansResult {
    pub k: usize,
    pub dimension: usize,
    pub centroids: Vec<Vec<f32>>,
    pub cluster_counts: Vec<f32>,
    pub assignments: Vec<usize>,
    pub final_inertia: f32,
    pub epochs_completed: usize,
}

/// The e-means clustering engine.
pub struct EMeansClusterer {
    config: EMeansConfig,
}

impl EMeansClusterer {
    pub fn new(config: EMeansConfig) -> Self {
        Self { config }
    }

    /// Fits e-means on a collection of continuous embedding vectors.
    pub fn fit(&self, vectors: &[Vec<f32>]) -> Result<EMeansResult> {
        let n = vectors.len();
        if n == 0 {
            return Err(OxideError::Ml(
                "Cannot fit e-means on empty vector dataset".into(),
            ));
        }
        let dim = vectors[0].len();
        if dim == 0 {
            return Err(OxideError::Ml("Vector dimension must be non-zero".into()));
        }
        for (idx, v) in vectors.iter().enumerate() {
            if v.len() != dim {
                return Err(OxideError::Ml(format!(
                    "Vector dimension mismatch at index {}: expected {}, got {}",
                    idx,
                    dim,
                    v.len()
                )));
            }
        }

        let k = self.config.k.min(n);
        let gamma = self.config.compute_decay_rate(n);

        // Accelerated O(K N d) running-minimum k-means++ spread initialization
        let mut centroids = Vec::with_capacity(k);
        centroids.push(vectors[0].clone());

        let mut min_distances: Vec<f32> = vectors
            .iter()
            .map(|v| euclidean_sq(v, &centroids[0]))
            .collect();

        while centroids.len() < k {
            let mut best_dist = -1.0f32;
            let mut best_idx = 0;

            for (i, &d) in min_distances.iter().enumerate() {
                if d > best_dist {
                    best_dist = d;
                    best_idx = i;
                }
            }

            let new_c = vectors[best_idx].clone();
            // Update running min distances in O(N d)
            for (i, v) in vectors.iter().enumerate() {
                let d = euclidean_sq(v, &new_c);
                if d < min_distances[i] {
                    min_distances[i] = d;
                }
            }
            centroids.push(new_c);
        }

        let mut cluster_counts = vec![1.0f32; k];
        let mut cluster_sums = centroids.clone();

        let batch_size = self.config.batch_size.min(n).max(1);
        let mut step = 0;
        let mut epochs_completed = 0;

        for epoch in 0..self.config.max_epochs {
            epochs_completed = epoch + 1;
            let mut offset = 0;

            while offset < n {
                let end = (offset + batch_size).min(n);
                let batch = &vectors[offset..end];
                offset = end;
                step += 1;

                // 1. Assign points in batch to nearest centroid
                for x in batch {
                    let mut nearest_c = 0;
                    let mut min_d = f32::INFINITY;

                    for (c_idx, c) in centroids.iter().enumerate() {
                        let d = euclidean_sq(x, c);
                        if d < min_d {
                            min_d = d;
                            nearest_c = c_idx;
                        }
                    }

                    // 2. Exponential Moving Average update:
                    // S_k = (1 - gamma) * S_k + gamma * x
                    // w_k = (1 - gamma) * w_k + gamma
                    // mu_k = S_k / w_k (Direct closed-form EMA centroid)
                    cluster_counts[nearest_c] = (1.0 - gamma) * cluster_counts[nearest_c] + gamma;
                    let w = cluster_counts[nearest_c].max(1e-6);

                    for d in 0..dim {
                        let new_sum = (1.0 - gamma) * cluster_sums[nearest_c][d] + gamma * x[d];
                        cluster_sums[nearest_c][d] = new_sum;
                        centroids[nearest_c][d] = new_sum / w;
                    }
                }

                // 3. Periodic Dead-Cluster Revival
                if step % self.config.revival_frequency == 0 {
                    let total_weight: f32 = cluster_counts.iter().sum();
                    let threshold = self.config.dead_cluster_threshold * total_weight / k as f32;

                    for c_idx in 0..k {
                        if cluster_counts[c_idx] < threshold {
                            // Find vector with largest distance to its current centroid
                            let mut max_err = -1.0f32;
                            let mut revival_vec = &vectors[0];

                            for x in batch {
                                let d = euclidean_sq(x, &centroids[c_idx]);
                                if d > max_err {
                                    max_err = d;
                                    revival_vec = x;
                                }
                            }

                            centroids[c_idx] = revival_vec.clone();
                            cluster_sums[c_idx] = revival_vec.clone();
                            cluster_counts[c_idx] = 1.0;
                        }
                    }
                }
            }
        }

        // Final assignment & inertia calculation
        let mut assignments = Vec::with_capacity(n);
        let mut final_inertia = 0.0f32;

        for x in vectors {
            let mut nearest = 0;
            let mut min_d = f32::INFINITY;

            for (c_idx, c) in centroids.iter().enumerate() {
                let d = euclidean_sq(x, c);
                if d < min_d {
                    min_d = d;
                    nearest = c_idx;
                }
            }

            assignments.push(nearest);
            final_inertia += min_d;
        }

        Ok(EMeansResult {
            k,
            dimension: dim,
            centroids,
            cluster_counts,
            assignments,
            final_inertia,
            epochs_completed,
        })
    }

    /// Predicts the nearest cluster index for a query vector.
    pub fn predict(centroids: &[Vec<f32>], vector: &[f32]) -> Result<usize> {
        if centroids.is_empty() {
            return Err(OxideError::Ml(
                "No centroids available for prediction".into(),
            ));
        }
        let mut nearest = 0;
        let mut min_d = f32::INFINITY;

        for (i, c) in centroids.iter().enumerate() {
            let d = euclidean_sq(vector, c);
            if d < min_d {
                min_d = d;
                nearest = i;
            }
        }
        Ok(nearest)
    }
}

#[inline(always)]
fn euclidean_sq(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| {
            let diff = x - y;
            diff * diff
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_emeans_clustering_convergence() {
        let mut data = Vec::new();
        // Cluster 1 around (10.0, 10.0)
        for i in 0..50 {
            data.push(vec![10.0 + (i as f32 * 0.02), 10.0 - (i as f32 * 0.02)]);
        }
        // Cluster 2 around (-10.0, -10.0)
        for i in 0..50 {
            data.push(vec![-10.0 + (i as f32 * 0.02), -10.0 - (i as f32 * 0.02)]);
        }

        let config = EMeansConfig {
            k: 2,
            batch_size: 16,
            max_epochs: 3,
            ..Default::default()
        };
        let clusterer = EMeansClusterer::new(config);
        let res = clusterer.fit(&data).unwrap();

        assert_eq!(res.k, 2);
        assert_eq!(res.centroids.len(), 2);
        assert_eq!(res.assignments.len(), 100);

        // First 50 points should share one cluster, last 50 points the other
        let first_cluster = res.assignments[0];
        let second_cluster = res.assignments[50];
        assert_ne!(first_cluster, second_cluster);

        for &a in &res.assignments[0..50] {
            assert_eq!(a, first_cluster);
        }
        for &a in &res.assignments[50..100] {
            assert_eq!(a, second_cluster);
        }
    }
}
