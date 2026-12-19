export type Scope = "repo" | "org";
export type AuthMode = "github_app" | "pat";
export type OsMode = "linux" | "macos" | "both";
export type LinuxRuntime = "colima" | "docker" | "orbstack";
export type MemPressurePause = "warn" | "critical";
export type ProviderKind = "local" | "github_free" | "label";
export type TabId = "overview" | "workers" | "cache" | "router";

export interface Provider {
  name: string;
  kind: ProviderKind;
  label: string;
  monthly_cap_percent?: number | null;
}

export interface AppConfig {
  github: {
    scope: Scope;
    target: string;
    auth_mode: AuthMode;
    private_repos_only: boolean;
    app_id: string;
    installation_id: string;
    included_minutes: number;
  };
  runners: {
    os_mode: OsMode;
    linux_runtime: LinuxRuntime;
    max_concurrent: number;
    container_memory_gb: number;
    min_idle: number;
    max_idle: number;
    node_max_old_space_mb: number;
    container_platform: string;
  };
  scaling: {
    poll_interval_sec: number;
    cpu_pause_percent: number;
    mem_pressure_pause: MemPressurePause;
    cooldown_samples: number;
    pause_when_user_active: boolean;
  };
  cache: {
    root_dir: string;
    max_total_gb: number;
    disk_free_watermark_gb: number;
    disk_hard_floor_gb: number;
    max_age_days: number;
  };
  router: {
    state_variable: string;
    push_on_change: boolean;
    heartbeat_interval_sec: number;
    offline_timeout_sec: number;
  };
  providers: Provider[];
  onboarding_completed: boolean;
}

export interface HistoryPoint {
  at_unix: number;
  cpu_percent: number;
  mem_used_percent: number;
  disk_free_gb: number;
}

export interface WorkerView {
  id: string;
  os: string;
  status: string;
  job_name: string | null;
  elapsed_sec: number;
  memory_used_mb: number;
  memory_limit_mb: number;
  started_unix: number;
}

export interface CacheEntryView {
  path: string;
  kind: string;
  size_bytes: number;
  last_access_unix: number;
  locked: boolean;
}

export interface CacheGroupView {
  kind: string;
  bytes: number;
  entries: number;
}

export interface CacheView {
  total_bytes: number;
  max_bytes: number;
  last_cleanup_unix: number | null;
  groups: CacheGroupView[];
  entries: CacheEntryView[];
}

export interface JobDistribution {
  local: number;
  github_free: number;
  external: number;
}

export interface SyncRecord {
  at_unix: number;
  reason: string;
  ok: boolean;
  detail: string;
  free_slots: number;
  overflow_label: string;
  payload_json: string;
}

export interface CredentialStatus {
  auth_mode: string;
  pat_configured: boolean;
  app_key_configured: boolean;
}

export interface LaunchAgentStatus {
  supported: boolean;
  plist_present: boolean;
  loaded: boolean;
  label: string;
  plist_path: string;
  detail: string;
}

export interface ManifestProgress {
  stage: string;
  detail: string;
}

export interface ManifestFlowResult {
  app_id: string;
  slug: string;
  html_url: string;
  install_url: string;
  pem_stored: boolean;
  snapshot: Snapshot;
}

export interface InstallationDetection {
  installation_id: string;
  account_login: string;
  target_type: string;
  exact: boolean;
  snapshot: Snapshot;
}

export interface PermissionCheck {
  name: string;
  ok: boolean;
  detail: string;
}

export interface ConnectionReport {
  auth_ok: boolean;
  private_ok: boolean;
  rejected_public: boolean;
  runners_ok: boolean;
  variables_ok: boolean;
  target: string;
  scope: string;
  auth_mode: string;
  checks: PermissionCheck[];
  summary: string;
}

export interface StatusCard {
  id: string;
  title: string;
  health: "ok" | "warn" | "bad" | string;
  detail: string;
}

export interface EnvironmentReport {
  os_name: string;
  os_version: string;
  ram_gb: number;
  disk_free_gb: number;
  disk_total_gb: number;
  cards: StatusCard[];
  tips: string[];
}

export interface ColimaSetupResult {
  ok: boolean;
  detail: string;
  log: string;
  environment: EnvironmentReport;
}

export interface Snapshot {
  cpu_percent: number;
  mem_used_percent: number;
  mem_pressure: string;
  disk_free_gb: number;
  disk_total_gb: number;
  user_active: boolean;
  history: HistoryPoint[];
  workers: WorkerView[];
  active_slots: number;
  idle_slots: number;
  max_concurrent: number;
  concurrency_cap: number;
  free_slots: number;
  paused: boolean;
  manual_pause: boolean;
  draining: boolean;
  pause_reason: string | null;
  distribution: JobDistribution;
  cache: CacheView;
  billing_percent: number | null;
  billing_net_amount?: number | null;
  billing_used_minutes: number | null;
  billing_included_minutes: number | null;
  billing_note: string | null;
  overflow_label: string;
  mac_label: string;
  state_json: string;
  sync_history: SyncRecord[];
  route_yaml: string;
  config: AppConfig;
  last_error: string | null;
  credentials: CredentialStatus;
  now_unix: number;
}
