import type { AppConfig, Snapshot, WorkerView } from "../types";
import { routeYaml, stateJson } from "./yaml";

const NOW = 1_765_000_000;

function config(): AppConfig {
  return {
    github: {
      scope: "org",
      target: "your-org-or-repo",
      auth_mode: "github_app",
      private_repos_only: true,
      app_id: "",
      installation_id: "",
      included_minutes: 2000,
    },
    runners: {
      os_mode: "linux",
      linux_runtime: "docker",
      max_concurrent: 2,
      container_memory_gb: 6,
      min_idle: 1,
      max_idle: 2,
      node_max_old_space_mb: 4096,
      container_platform: "linux/arm64",
    },
    scaling: {
      poll_interval_sec: 10,
      cpu_pause_percent: 80,
      mem_pressure_pause: "warn",
      cooldown_samples: 3,
      pause_when_user_active: false,
    },
    cache: {
      root_dir: "~/Library/Application Support/MiniRunner/cache",
      max_total_gb: 30,
      disk_free_watermark_gb: 25,
      disk_hard_floor_gb: 12,
      max_age_days: 14,
    },
    router: {
      state_variable: "MINIRUNNER_STATE",
      push_on_change: true,
      heartbeat_interval_sec: 120,
      offline_timeout_sec: 300,
    },
    providers: [
      { name: "Mac mini", kind: "local", label: "minirunner-linux", monthly_cap_percent: null },
      { name: "GitHub Free", kind: "github_free", label: "ubuntu-latest", monthly_cap_percent: 80 },
      {
        name: "Blacksmith",
        kind: "label",
        label: "blacksmith-4vcpu-ubuntu-2404",
        monthly_cap_percent: null,
      },
    ],
  };
}

function history(): Snapshot["history"] {
  const points = [];
  for (let index = 0; index < 28; index += 1) {
    points.push({
      at_unix: NOW - (28 - index) * 10,
      cpu_percent: 16 + Math.sin(index / 3) * 8,
      mem_used_percent: 38 + Math.cos(index / 4) * 5,
      disk_free_gb: 64 - index * 0.05,
    });
  }
  return points;
}

function refreshDerived(state: Snapshot): void {
  const cfg = state.config;
  const local = cfg.providers.find((provider) => provider.kind === "local");
  const overflow = cfg.providers.find((provider) => provider.kind !== "local");
  state.mac_label = local?.label ?? "minirunner-linux";
  state.overflow_label = state.manual_pause || state.draining
    ? overflow?.label ?? "ubuntu-latest"
    : (state.billing_percent ?? 0) >= (overflow?.monthly_cap_percent ?? 80) &&
        cfg.providers.some((provider) => provider.kind === "label")
      ? (cfg.providers.find((provider) => provider.kind === "label")?.label ??
        overflow?.label ??
        "ubuntu-latest")
      : (overflow?.label ?? "ubuntu-latest");
  state.max_concurrent = cfg.runners.max_concurrent;
  state.active_slots = state.workers.filter((worker) => worker.status === "busy" || worker.status === "draining").length;
  state.idle_slots = state.workers.filter((worker) => worker.status === "idle").length;
  state.free_slots = state.paused ? 0 : state.idle_slots;
  state.concurrency_cap = state.paused ? 0 : cfg.runners.max_concurrent;
  state.route_yaml = routeYaml(cfg);
  state.state_json = stateJson(state.free_slots, state.mac_label, state.overflow_label, state.now_unix);
  state.cache.total_bytes = state.cache.entries.reduce((sum, entry) => sum + entry.size_bytes, 0);
  state.cache.max_bytes = cfg.cache.max_total_gb * 1024 * 1024 * 1024;
  const groups = new Map<string, { bytes: number; entries: number }>();
  for (const entry of state.cache.entries) {
    const group = groups.get(entry.kind) ?? { bytes: 0, entries: 0 };
    group.bytes += entry.size_bytes;
    group.entries += 1;
    groups.set(entry.kind, group);
  }
  state.cache.groups = [...groups.entries()].map(([kind, group]) => ({
    kind,
    bytes: group.bytes,
    entries: group.entries,
  }));
}

function createState(): Snapshot {
  const initialConfig = config();
  const state: Snapshot = {
    cpu_percent: 22,
    mem_used_percent: 41,
    mem_pressure: "normal",
    disk_free_gb: 62.4,
    disk_total_gb: 256,
    user_active: false,
    history: history(),
    workers: [
      {
        id: "w1",
        os: "linux",
        status: "busy",
        job_name: "next-build",
        elapsed_sec: 86,
        memory_used_mb: 2140,
        memory_limit_mb: 6144,
        started_unix: NOW - 86,
      },
      {
        id: "w2",
        os: "linux",
        status: "idle",
        job_name: null,
        elapsed_sec: 40,
        memory_used_mb: 180,
        memory_limit_mb: 6144,
        started_unix: NOW - 40,
      },
    ],
    active_slots: 1,
    idle_slots: 1,
    max_concurrent: 2,
    concurrency_cap: 2,
    free_slots: 1,
    paused: false,
    manual_pause: false,
    draining: false,
    pause_reason: null,
    distribution: { local: 7, github_free: 3, external: 1 },
    cache: {
      total_bytes: 0,
      max_bytes: 30 * 1024 * 1024 * 1024,
      last_cleanup_unix: NOW - 3600,
      groups: [],
      entries: [
        {
          path: "/Users/mini/Library/Application Support/MiniRunner/cache/pnpm/store",
          kind: "pnpm",
          size_bytes: 8.2 * 1024 * 1024 * 1024,
          last_access_unix: NOW - 120,
          locked: true,
        },
        {
          path: "/Users/mini/Library/Application Support/MiniRunner/cache/next/acme-web",
          kind: "next",
          size_bytes: 3.4 * 1024 * 1024 * 1024,
          last_access_unix: NOW - 400,
          locked: false,
        },
        {
          path: "/Users/mini/Library/Application Support/MiniRunner/cache/cargo/registry",
          kind: "cargo",
          size_bytes: 1.1 * 1024 * 1024 * 1024,
          last_access_unix: NOW - 86_400 * 10,
          locked: false,
        },
        {
          path: "/Users/mini/Library/Application Support/MiniRunner/cache/npm/content",
          kind: "npm",
          size_bytes: 640 * 1024 * 1024,
          last_access_unix: NOW - 7200,
          locked: false,
        },
      ],
    },
    billing_percent: 42,
    billing_used_minutes: 840,
    billing_included_minutes: 2000,
    billing_note: null,
    overflow_label: "ubuntu-latest",
    mac_label: "minirunner-linux",
    state_json: "",
    sync_history: [
      {
        at_unix: NOW - 130,
        reason: "change",
        ok: true,
        detail: "updated",
        free_slots: 1,
        overflow_label: "ubuntu-latest",
        payload_json: stateJson(1, "minirunner-linux", "ubuntu-latest", NOW - 130),
      },
      {
        at_unix: NOW - 20,
        reason: "heartbeat",
        ok: true,
        detail: "updated",
        free_slots: 1,
        overflow_label: "ubuntu-latest",
        payload_json: stateJson(1, "minirunner-linux", "ubuntu-latest", NOW - 20),
      },
    ],
    route_yaml: "",
    config: initialConfig,
    last_error: null,
    credentials: {
      auth_mode: "github_app",
      pat_configured: false,
      app_key_configured: false,
    },
    now_unix: NOW,
  };
  refreshDerived(state);
  return state;
}

let state = createState();
let frame = 0;
let nextWorker = 3;

export function previewSnapshot(): Snapshot {
  frame += 1;
  state.now_unix += 2;
  state.cpu_percent = Math.round((20 + Math.sin(frame / 3) * 9) * 10) / 10;
  state.mem_used_percent = Math.round((40 + Math.cos(frame / 5) * 4) * 10) / 10;
  state.history.push({
    at_unix: state.now_unix,
    cpu_percent: state.cpu_percent,
    mem_used_percent: state.mem_used_percent,
    disk_free_gb: state.disk_free_gb,
  });
  if (state.history.length > 60) state.history.shift();
  state.workers = state.workers.map((worker) => ({
    ...worker,
    elapsed_sec: worker.elapsed_sec + 2,
  }));
  refreshDerived(state);
  return structuredClone(state);
}

function validate(configValue: AppConfig): string | null {
  if (!configValue.github.private_repos_only) {
    return "github.private_repos_only must stay true. MiniRunner only serves private repositories.";
  }
  const runners = configValue.runners;
  if (runners.min_idle > runners.max_idle || runners.max_idle > runners.max_concurrent) {
    return "Keep min idle ≤ max idle ≤ max concurrent.";
  }
  if (runners.container_memory_gb * runners.max_concurrent > 14 && runners.os_mode !== "macos") {
    return "container memory × concurrency must stay at or below 14 GB on a 16 GB Mac mini.";
  }
  if (configValue.cache.disk_hard_floor_gb >= configValue.cache.disk_free_watermark_gb) {
    return "The disk hard floor must be lower than the free-space watermark.";
  }
  const locals = configValue.providers.filter((provider) => provider.kind === "local");
  if (locals.length !== 1) return "Exactly one local provider is required.";
  if (!configValue.providers.some((provider) => provider.kind !== "local")) {
    return "Add a GitHub Free or label provider for overflow.";
  }
  return null;
}

export function previewSaveConfig(next: AppConfig): Snapshot {
  const error = validate(next);
  if (error) {
    state.last_error = error;
    throw new Error(error);
  }
  state.config = structuredClone(next);
  state.credentials.auth_mode = next.github.auth_mode;
  state.last_error = error;
  state.workers = state.workers.map((worker) => ({
    ...worker,
    memory_limit_mb: next.runners.container_memory_gb * 1024,
  }));
  refreshDerived(state);
  return structuredClone(state);
}

export function previewPause(): Snapshot {
  state.manual_pause = true;
  state.draining = false;
  state.paused = true;
  state.pause_reason = "manual";
  state.workers = state.workers
    .filter((worker) => worker.status !== "idle")
    .map((worker) => worker);
  refreshDerived(state);
  pushSync("change");
  return structuredClone(state);
}

export function previewResume(): Snapshot {
  state.manual_pause = false;
  state.draining = false;
  state.paused = false;
  state.pause_reason = null;
  if (!state.workers.some((worker) => worker.status === "idle") && state.workers.length < state.config.runners.max_concurrent) {
    state.workers.push(idleWorker());
  }
  refreshDerived(state);
  pushSync("change");
  return structuredClone(state);
}

export function previewDrain(): Snapshot {
  state.manual_pause = true;
  state.draining = true;
  state.paused = true;
  state.pause_reason = "drain";
  state.workers = state.workers
    .filter((worker) => worker.status !== "idle")
    .map((worker) => ({ ...worker, status: "draining" }));
  refreshDerived(state);
  pushSync("change");
  return structuredClone(state);
}

export function previewSync(): Snapshot {
  pushSync("manual");
  state.last_error = null;
  refreshDerived(state);
  return structuredClone(state);
}

export function previewRestart(id: string): Snapshot {
  const worker = state.workers.find((item) => item.id === id);
  if (!worker) {
    state.last_error = `unknown worker ${id}`;
    return structuredClone(state);
  }
  if (worker.status === "busy" || worker.status === "draining") {
    worker.status = "draining";
  } else {
    state.workers = state.workers.filter((item) => item.id !== id);
    state.workers.push(idleWorker());
  }
  refreshDerived(state);
  return structuredClone(state);
}

export function previewEvict(paths: string[]): Snapshot {
  const selected = new Set(paths);
  state.cache.entries = state.cache.entries.filter(
    (entry) => entry.locked || !selected.has(entry.path),
  );
  state.disk_free_gb = Math.min(state.disk_total_gb, state.disk_free_gb + 1.2);
  refreshDerived(state);
  return structuredClone(state);
}

export function previewCleanup(): Snapshot {
  const unlocked = state.cache.entries
    .filter((entry) => !entry.locked)
    .sort((left, right) => left.last_access_unix - right.last_access_unix);
  if (unlocked[0]) {
    state.cache.entries = state.cache.entries.filter((entry) => entry.path !== unlocked[0].path);
  }
  state.cache.last_cleanup_unix = state.now_unix;
  state.disk_free_gb = Math.min(state.disk_total_gb, state.disk_free_gb + 0.8);
  refreshDerived(state);
  return structuredClone(state);
}

export function previewSetSecret(account: string): Snapshot {
  if (account === "github_pat") state.credentials.pat_configured = true;
  if (account === "github_app_private_key") state.credentials.app_key_configured = true;
  state.last_error = null;
  return structuredClone(state);
}

export function previewDeleteSecret(account: string): Snapshot {
  if (account === "github_pat") state.credentials.pat_configured = false;
  if (account === "github_app_private_key") state.credentials.app_key_configured = false;
  return structuredClone(state);
}

function idleWorker(): WorkerView {
  const id = `w${nextWorker}`;
  nextWorker += 1;
  return {
    id,
    os: state.config.runners.os_mode === "macos" ? "macos" : "linux",
    status: "idle",
    job_name: null,
    elapsed_sec: 0,
    memory_used_mb: 160,
    memory_limit_mb: state.config.runners.container_memory_gb * 1024,
    started_unix: state.now_unix,
  };
}

function pushSync(reason: string): void {
  refreshDerived(state);
  state.sync_history.push({
    at_unix: state.now_unix,
    reason,
    ok: true,
    detail: "updated",
    free_slots: state.free_slots,
    overflow_label: state.overflow_label,
    payload_json: state.state_json,
  });
  if (state.sync_history.length > 12) state.sync_history.shift();
}
