mod gitops;
mod model;
mod models;
mod pricing;
mod probe;
mod runtime;
mod store;
mod usage;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;

pub use gitops::is_git_repo;
pub use model::{display_argv, Command, ProviderKind, Receipt};
pub use models::{
    fallback_model_catalog as provider_model_catalog_fallback,
    fallback_models as provider_models_fallback, ModelInfo,
};
pub use pricing::{ContextPriceTier, ModelPrice, PricingCatalog, PricingStatus};
pub use probe::{
    resolve_claude_native_binary, test_network_connectivity, NetworkConfig, ProxyMode,
};
pub use store::{LaunchRecord, ThreadSnapshot};
pub use usage::{
    default_context_limit, estimate_cost_usd, ProviderUsageSummary, RateLimitWindow, ThreadUsage,
    UsagePeriod,
};

use runtime::Host;
use store::Store;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageStats {
    pub db_bytes: u64,
    pub worktree_count: usize,
    pub orphan_worktree_count: usize,
    pub worktree_bytes: u64,
    pub io_log_bytes: u64,
}

pub fn product_name() -> &'static str {
    "Niubia"
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub revert_fail: bool,
    pub fail_new_after: Option<u32>,
    pub fail_prompt_after: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            revert_fail: false,
            fail_new_after: None,
            fail_prompt_after: None,
        }
    }
}

pub struct Core {
    store: Arc<Store>,
    host: Arc<Host>,
    worker: Mutex<Option<JoinHandle<()>>>,
    home: PathBuf,
    binaries: Arc<RwLock<HashMap<ProviderKind, PathBuf>>>,
}

impl Core {
    pub fn open(
        home: impl Into<PathBuf>,
        binaries: HashMap<ProviderKind, PathBuf>,
    ) -> Result<Self, String> {
        Self::open_with(home, binaries, Settings::default())
    }

    pub fn open_with(
        home: impl Into<PathBuf>,
        binaries: HashMap<ProviderKind, PathBuf>,
        settings: Settings,
    ) -> Result<Self, String> {
        let home = home.into();
        std::fs::create_dir_all(&home).map_err(|err| err.to_string())?;
        let _ = std::fs::create_dir_all(home.join("profiles").join("antigravity"));
        pricing::init_from_home(&home);
        let store = Store::open(&home)?;
        let net_cfg = load_network_config(&store);
        probe::set_network_config(net_cfg);
        if pricing::needs_periodic_refresh() {
            Store::spawn_pricing_refresh(store.clone(), false);
        }
        Store::spawn_model_catalog_refresh(store.clone(), false);
        let binaries = Arc::new(RwLock::new(binaries));
        let host = Host::new(store.clone(), home.clone(), binaries.clone(), settings);
        let worker_store = store.clone();
        let worker_host = host.clone();
        let worker = std::thread::spawn(move || runtime::run_worker(worker_store, worker_host));
        Ok(Self {
            store,
            host,
            worker: Mutex::new(Some(worker)),
            home,
            binaries,
        })
    }

    pub fn set_binaries(&self, binaries: HashMap<ProviderKind, PathBuf>) {
        if let Ok(mut guard) = self.binaries.write() {
            *guard = binaries;
        }
    }

    pub fn submit(&self, command: Command) -> Receipt {
        let binaries = self.binaries.read().expect("binaries").clone();
        self.store.submit(command, &binaries)
    }

    pub fn snapshot(&self, thread_id: &str) -> Option<ThreadSnapshot> {
        self.store.snapshot(thread_id)
    }

    pub fn launches(&self) -> Vec<LaunchRecord> {
        self.store.launches()
    }

    pub fn outbox_count(&self) -> i64 {
        self.store.outbox_count()
    }

    pub fn pending_jobs(&self) -> i64 {
        self.store.pending_jobs()
    }

    pub fn thread_count(&self) -> i64 {
        self.store.thread_count()
    }

    pub fn list_threads(&self) -> Vec<ThreadSnapshot> {
        self.store.list_threads()
    }

    /// Monotonically increasing revision bumped on every SQLite/pricing mutation so UI polling
    /// skips all database and disk work when idle.
    pub fn revision(&self) -> u64 {
        self.store.revision().wrapping_add(pricing::revision())
    }

    pub fn provider_usage_summaries(&self) -> Vec<ProviderUsageSummary> {
        self.store.provider_usage_summaries(UsagePeriod::All)
    }

    pub fn provider_usage_summaries_for(&self, period: UsagePeriod) -> Vec<ProviderUsageSummary> {
        self.store.provider_usage_summaries(period)
    }

    pub fn period_thread_usages(&self, period: UsagePeriod) -> HashMap<String, ThreadUsage> {
        self.store.period_thread_usages(period)
    }

    pub fn provider_models(&self, provider: ProviderKind) -> Vec<String> {
        self.store.provider_models(provider)
    }

    pub fn provider_model_catalog(&self, provider: ProviderKind) -> Vec<ModelInfo> {
        self.store.provider_model_catalog(provider)
    }

    pub fn provider_model_catalog_updated_at(&self, provider: ProviderKind) -> Option<u64> {
        self.store.provider_model_catalog_updated_at(provider)
    }

    pub fn refresh_model_catalogs(&self) {
        models::invalidate_local_catalog_cache();
        Store::spawn_model_catalog_refresh(self.store.clone(), true);
    }

    pub fn pricing_status(&self) -> PricingStatus {
        pricing::status()
    }

    pub fn pricing_overrides_path(&self) -> PathBuf {
        pricing::overrides_path(&self.home)
    }

    pub fn pricing_overrides_count(&self) -> usize {
        pricing::overrides_count()
    }

    pub fn ensure_pricing_overrides_file(&self) -> Result<PathBuf, String> {
        pricing::ensure_overrides_file(&self.home)
    }

    pub fn reload_pricing_overrides(&self) -> usize {
        let count = pricing::reload_overrides(&self.home);
        self.store.reprice_estimated_usage();
        count
    }

    pub fn refresh_pricing(&self) {
        Store::spawn_pricing_refresh(self.store.clone(), true);
    }

    pub fn apply_pricing_catalog(&self, catalog: PricingCatalog) {
        pricing::install_catalog_in_memory(catalog);
        self.store.reprice_estimated_usage();
    }

    pub fn network_config(&self) -> NetworkConfig {
        load_network_config(&self.store)
    }

    pub fn set_network_config(&self, cfg: NetworkConfig) {
        self.store.set_kv("net.proxy_mode", cfg.mode.as_str());
        self.store
            .set_kv("net.custom_proxy", cfg.custom_proxy.trim());
        self.store.set_kv(
            "net.inject_cli_proxy",
            if cfg.inject_cli_proxy { "1" } else { "0" },
        );
        probe::set_network_config(cfg);
    }

    pub fn test_network_connectivity(&self) -> Result<String, String> {
        probe::test_network_connectivity()
    }

    pub fn clear_caches(&self) {
        pricing::clear_catalog_cache(&self.home);
        self.store.clear_model_catalog_caches();
    }

    pub fn storage_stats(&self) -> StorageStats {
        let mut db_bytes = 0u64;
        for name in ["state.sqlite", "state.sqlite-wal", "state.sqlite-shm"] {
            if let Ok(meta) = std::fs::metadata(self.home.join(name)) {
                db_bytes = db_bytes.saturating_add(meta.len());
            }
        }
        let io_log_bytes = std::fs::metadata(self.io_log())
            .map(|m| m.len())
            .unwrap_or(0);
        let active_ids = self.store.active_thread_ids();
        let wt_root = self.home.join("worktrees");
        let mut worktree_count = 0usize;
        let mut orphan_worktree_count = 0usize;
        let mut worktree_bytes = 0u64;
        if let Ok(entries) = std::fs::read_dir(&wt_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                worktree_count += 1;
                let name = entry.file_name().to_string_lossy().to_string();
                if !active_ids.contains(&name) {
                    orphan_worktree_count += 1;
                }
                worktree_bytes = worktree_bytes.saturating_add(dir_size_bytes(&path));
            }
        }
        StorageStats {
            db_bytes,
            worktree_count,
            orphan_worktree_count,
            worktree_bytes,
            io_log_bytes,
        }
    }

    pub fn prune_orphan_worktrees(&self) -> (usize, u64) {
        let active_ids = self.store.active_thread_ids();
        let wt_root = self.home.join("worktrees");
        let mut removed = 0usize;
        let mut freed = 0u64;
        if let Ok(entries) = std::fs::read_dir(&wt_root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if active_ids.contains(&name) {
                    continue;
                }
                let size = dir_size_bytes(&path);
                if std::fs::remove_dir_all(&path).is_ok() {
                    removed += 1;
                    freed = freed.saturating_add(size);
                }
            }
        }
        (removed, freed)
    }

    pub fn get_kv(&self, key: &str) -> Option<String> {
        self.store.kv(key)
    }

    pub fn set_kv(&self, key: &str, value: &str) {
        self.store.set_kv(key, value);
    }

    pub fn delete_kv(&self, key: &str) {
        self.store.delete_kv(key);
    }

    pub fn terminal_output(&self) -> Option<String> {
        self.store.kv("terminal")
    }

    pub fn io_log(&self) -> PathBuf {
        self.home.join("io.log")
    }

    pub fn release_path(&self) -> PathBuf {
        self.home.join("release")
    }

    pub fn home(&self) -> &std::path::Path {
        &self.home
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.store.request_stop();
        self.host.retire_all();
        if let Some(handle) = self.worker.lock().expect("worker").take() {
            let _ = handle.join();
        }
        self.host.retire_all();
    }
}

fn load_network_config(store: &Store) -> NetworkConfig {
    let mode = store
        .kv("net.proxy_mode")
        .as_deref()
        .map(ProxyMode::parse)
        .unwrap_or_default();
    let custom_proxy = store.kv("net.custom_proxy").unwrap_or_default();
    let inject_cli_proxy = store.kv("net.inject_cli_proxy").as_deref() == Some("1");
    NetworkConfig {
        mode,
        custom_proxy,
        inject_cli_proxy,
    }
}

fn dir_size_bytes(root: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_network_config_overrides_and_orphan_worktrees() {
        std::env::set_var("NIUBIA_DISABLE_NETWORK_PROBE", "1");
        let tmp = std::env::temp_dir().join(format!(
            "niubia-settings-core-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let core = Core::open(&tmp, HashMap::new()).expect("open core");

        // Network config persists to KV
        let cfg = NetworkConfig {
            mode: ProxyMode::Custom,
            custom_proxy: "http://127.0.0.1:7897".into(),
            inject_cli_proxy: true,
        };
        core.set_network_config(cfg.clone());
        assert_eq!(core.network_config(), cfg);
        assert_eq!(
            probe::effective_cli_proxy_url().as_deref(),
            Some("http://127.0.0.1:7897")
        );

        // Pricing overrides file creation and reload
        let path = core
            .ensure_pricing_overrides_file()
            .expect("overrides file");
        assert!(path.is_file());
        assert!(core.reload_pricing_overrides() >= 1);

        // Orphan worktree detection and pruning
        let orphan = tmp.join("worktrees").join("orphan-thread-999");
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::write(orphan.join("sample.txt"), b"hello world").unwrap();
        let stats = core.storage_stats();
        assert_eq!(stats.worktree_count, 1);
        assert_eq!(stats.orphan_worktree_count, 1);
        assert!(stats.worktree_bytes >= 11);

        let (pruned, freed) = core.prune_orphan_worktrees();
        assert_eq!(pruned, 1);
        assert!(freed >= 11);
        assert_eq!(core.storage_stats().orphan_worktree_count, 0);

        // Cache clear & delete_kv
        core.set_kv("tmp.key", "1");
        assert_eq!(core.get_kv("tmp.key").as_deref(), Some("1"));
        core.delete_kv("tmp.key");
        assert_eq!(core.get_kv("tmp.key"), None);
        core.clear_caches();

        // Restore default network config for other tests
        core.set_network_config(NetworkConfig::default());
        drop(core);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
