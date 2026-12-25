use dashmap::{DashMap, DashSet};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::sync::Arc;
use std::time::Duration;

use crate::RuntimeError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidecarStatus {
    Registered,
    Running,
    Unhealthy,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarDescriptor {
    pub name: String,
    pub endpoint_url: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub status: SidecarStatus,
    pub description: Option<String>,
}

pub struct SidecarHost {
    services: Arc<DashMap<String, SidecarDescriptor>>,
    health_cache: Arc<DashMap<String, std::time::Instant>>,
    probing: Arc<DashSet<String>>,
    client: reqwest::Client,
}

impl Default for SidecarHost {
    fn default() -> Self {
        Self::new()
    }
}

impl SidecarHost {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_default();

        Self {
            services: Arc::new(DashMap::new()),
            health_cache: Arc::new(DashMap::new()),
            probing: Arc::new(DashSet::new()),
            client,
        }
    }

    /// Register a loopback sidecar service. HTTP requests can only register pre-running loopback
    /// service endpoints; spawning executable commands from JSON is strictly forbidden.
    pub fn register_service(
        &self,
        name: &str,
        endpoint_url: &str,
        command: Option<String>,
        args: Vec<String>,
        description: Option<String>,
    ) -> Result<(), RuntimeError> {
        if command.is_some() || !args.is_empty() {
            return Err(RuntimeError::SecurityError(
                "Spawning sidecar processes from HTTP requests is forbidden. Configure sidecars in node TOML.".to_string(),
            ));
        }

        let name_key = name.trim().to_lowercase();
        if name_key.is_empty() {
            return Err(RuntimeError::SecurityError(
                "A sidecar needs a name".to_string(),
            ));
        }
        let endpoint_url = endpoint_url.trim().to_string();
        if !is_loopback_http(&endpoint_url) {
            return Err(RuntimeError::SecurityError(
                "A sidecar URL must be http or https on localhost or 127.0.0.1".to_string(),
            ));
        }
        let descriptor = SidecarDescriptor {
            name: name.trim().to_string(),
            endpoint_url,
            command: None,
            args: Vec::new(),
            status: SidecarStatus::Registered,
            description,
        };
        self.services.insert(name_key, descriptor);
        Ok(())
    }

    /// Check if a sidecar service is registered
    pub fn has_service(&self, name: &str) -> bool {
        self.services.contains_key(&name.trim().to_lowercase())
    }

    /// List all registered sidecars
    pub fn list_services(&self) -> Vec<SidecarDescriptor> {
        self.services.iter().map(|kv| kv.value().clone()).collect()
    }

    /// Invoke an endpoint on a sidecar microservice over high-speed local IPC / loopback HTTP
    pub async fn invoke(
        &self,
        service_name: &str,
        path: &str,
        payload: &JsonValue,
    ) -> Result<JsonValue, RuntimeError> {
        const HEALTH_CACHE_TTL: Duration = Duration::from_secs(30);
        const HEALTH_STALE_AFTER: Duration = Duration::from_secs(15);
        let key = service_name.trim().to_lowercase();
        let cache_age = self.health_cache.get(&key).map(|ts| ts.elapsed());
        match cache_age {
            Some(elapsed) if elapsed < HEALTH_CACHE_TTL => {
                if elapsed >= HEALTH_STALE_AFTER && self.probing.insert(key.clone()) {
                    let services = Arc::clone(&self.services);
                    let health_cache = Arc::clone(&self.health_cache);
                    let probing = Arc::clone(&self.probing);
                    let client = self.client.clone();
                    let k_bg = key.clone();
                    tokio::spawn(async move {
                        let _ = probe_sidecar_health(&services, &health_cache, &client, &k_bg).await;
                        probing.remove(&k_bg);
                    });
                }
            }
            _ => {
                let is_healthy = self.check_health(service_name).await;
                if !is_healthy {
                    return Err(RuntimeError::Internal(format!(
                        "Sidecar microservice '{}' failed pre-call health probe",
                        service_name
                    )));
                }
            }
        }

        let full_url = {
            let descriptor = self.services.get(&key).ok_or_else(|| {
                RuntimeError::NotFound("SidecarService".to_string(), service_name.to_string())
            })?;
            let clean_path = path.trim_start_matches('/');
            let base = descriptor.endpoint_url.trim_end_matches('/');
            format!("{}/{}", base, clean_path)
        };

        let res = self
            .client
            .post(&full_url)
            .json(payload)
            .header("X-BOS-Sidecar-Client", "bosc-runtime")
            .send()
            .await
            .map_err(|e| {
                self.health_cache.remove(&key);
                if let Some(mut d) = self.services.get_mut(&key) {
                    d.status = SidecarStatus::Unhealthy;
                }
                RuntimeError::Internal(format!(
                    "Failed to communicate with sidecar '{}' at {}: {:?}",
                    service_name, full_url, e
                ))
            })?;

        if !res.status().is_success() {
            self.health_cache.remove(&key);
            if let Some(mut d) = self.services.get_mut(&key) {
                d.status = SidecarStatus::Unhealthy;
            }
            let status = res.status();
            let err_body = res.text().await.unwrap_or_default();
            return Err(RuntimeError::Internal(format!(
                "Sidecar '{}' responded with error status {}: {}",
                service_name, status, err_body
            )));
        }

        self.health_cache.insert(key, std::time::Instant::now());

        let body: JsonValue = res.json().await.map_err(|e| {
            RuntimeError::Internal(format!(
                "Failed to parse JSON response from sidecar '{}': {:?}",
                service_name, e
            ))
        })?;

        Ok(body)
    }

    /// Start a background health monitor that keeps registered sidecar caches warm out-of-band.
    pub fn start_health_monitor(
        self: &Arc<Self>,
        interval: Duration,
    ) -> tokio::task::JoinHandle<()> {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let Some(host) = weak.upgrade() else {
                    break;
                };
                let keys: Vec<String> = host.services.iter().map(|kv| kv.key().clone()).collect();
                for k in keys {
                    if host.probing.insert(k.clone()) {
                        let _ = probe_sidecar_health(
                            &host.services,
                            &host.health_cache,
                            &host.client,
                            &k,
                        )
                        .await;
                        host.probing.remove(&k);
                    }
                }
            }
        })
    }

    /// Check the health status of a sidecar microservice
    pub async fn check_health(&self, service_name: &str) -> bool {
        let key = service_name.trim().to_lowercase();
        probe_sidecar_health(&self.services, &self.health_cache, &self.client, &key).await
    }
}

async fn probe_sidecar_health(
    services: &DashMap<String, SidecarDescriptor>,
    health_cache: &DashMap<String, std::time::Instant>,
    client: &reqwest::Client,
    key: &str,
) -> bool {
    let Some(mut descriptor) = services.get(key).map(|d| d.value().clone()) else {
        return false;
    };
    let base = descriptor.endpoint_url.trim_end_matches('/');
    let health_url = format!("{}/health", base);
    let ok = client
        .get(&health_url)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);

    descriptor.status = if ok {
        SidecarStatus::Running
    } else {
        SidecarStatus::Unhealthy
    };
    if ok {
        health_cache.insert(key.to_string(), std::time::Instant::now());
    } else {
        health_cache.remove(key);
    }
    services.insert(key.to_string(), descriptor);
    ok
}


fn is_loopback_http(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(inner) = hostport.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    let host = host.trim().to_ascii_lowercase();
    host == "localhost" || host == "127.0.0.1" || host == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sidecar_registration_and_lookup() {
        let host = SidecarHost::new();
        host.register_service(
            "ai_forecaster",
            "http://127.0.0.1:5005",
            None,
            vec![],
            Some("Demand forecasting service already listening".to_string()),
        )
        .expect("loopback registration");

        assert!(host.has_service("ai_forecaster"));
        assert!(
            host.register_service("remote", "https://example.com/hook", None, vec![], None)
                .is_err()
        );
        let services = host.list_services();
        assert_eq!(services.len(), 1);
        assert_eq!(services[0].name, "ai_forecaster");
        assert_eq!(services[0].endpoint_url, "http://127.0.0.1:5005");
    }

    #[tokio::test]
    async fn test_sidecar_health_cache_eviction_on_failure() {
        let host = SidecarHost::new();
        host.register_service("cached_svc", "http://127.0.0.1:9", None, vec![], None)
            .unwrap();
        // Prime cache manually as if an earlier /health check succeeded within TTL.
        host.health_cache
            .insert("cached_svc".to_string(), std::time::Instant::now());
        assert!(host.health_cache.contains_key("cached_svc"));

        // Invoking an unreachable endpoint skips /health while warm, fails POST, and evicts cache.
        let err = host
            .invoke("cached_svc", "/predict", &serde_json::json!({"x": 1}))
            .await
            .expect_err("connection to port 9 should fail");
        assert!(err.to_string().contains("Failed to communicate with sidecar"));
        assert!(!host.health_cache.contains_key("cached_svc"));
    }
}
