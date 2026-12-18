import { useEffect, useMemo, useState } from "react";
import { Button, Card, Field, Gauge, Segmented, Sparkline, inputClass } from "./components";
import { cleanupCache, emergencyDrain, evictCache, pauseRunners, restartWorker, resumeRunners, saveConfig, setSecret, syncNow } from "./lib/api";
import { copyText, formatBytes, formatClock, formatDuration, formatGb } from "./lib/format";
import { routeYaml } from "./lib/yaml";
import type { AppConfig, Provider, ProviderKind, Snapshot } from "./types";

function errorText(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return "MiniRunner command failed";
}

function run(
  current: Snapshot,
  onSnapshot: (snapshot: Snapshot) => void,
  task: Promise<Snapshot>,
  after?: () => void,
) {
  void task
    .then((next) => {
      after?.();
      onSnapshot(next);
    })
    .catch((error: unknown) => {
      onSnapshot({ ...current, last_error: errorText(error) });
    });
}

function useDraft(snapshot: Snapshot) {
  const [draft, setDraft] = useState<AppConfig>(snapshot.config);
  const [dirty, setDirty] = useState(false);
  useEffect(() => {
    if (!dirty) setDraft(snapshot.config);
  }, [snapshot, dirty]);
  return {
    draft,
    dirty,
    setDirty,
    update(mutator: (config: AppConfig) => AppConfig) {
      setDraft((current) => mutator(current));
      setDirty(true);
    },
  };
}

export function OverviewTab({
  snapshot,
  onSnapshot,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
}) {
  const cpuTone = snapshot.cpu_percent >= 80 ? "red" : snapshot.cpu_percent >= 60 ? "orange" : "blue";
  const memTone = snapshot.mem_pressure === "critical" ? "red" : snapshot.mem_pressure === "warn" ? "orange" : "green";
  const diskUsed = snapshot.disk_total_gb > 0 ? ((snapshot.disk_total_gb - snapshot.disk_free_gb) / snapshot.disk_total_gb) * 100 : 0;
  const diskTone = snapshot.disk_free_gb < snapshot.config.cache.disk_hard_floor_gb ? "red" : snapshot.disk_free_gb < snapshot.config.cache.disk_free_watermark_gb ? "orange" : "blue";
  const totalJobs = snapshot.distribution.local + snapshot.distribution.github_free + snapshot.distribution.external;
  const parts = [
    { label: "Mac mini", value: snapshot.distribution.local, color: "#0A84FF" },
    { label: "GitHub Free", value: snapshot.distribution.github_free, color: "#30D158" },
    { label: "External", value: snapshot.distribution.external, color: "#FF9F0A" },
  ];
  return (
    <div className="space-y-4">
      {snapshot.paused && (
        <div className="rounded-2xl border border-amber-500/30 bg-amber-500/10 px-4 py-3 text-sm">
          Routing is paused{snapshot.pause_reason ? ` (${snapshot.pause_reason})` : ""}. New jobs use the overflow label
          {" "}
          <span className="font-semibold">{snapshot.overflow_label}</span>.
        </div>
      )}
      <div className="grid gap-4 lg:grid-cols-3">
        <Card title="CPU">
          <Gauge label="Usage" value={snapshot.cpu_percent} display={`${snapshot.cpu_percent.toFixed(0)}%`} tone={cpuTone} />
        </Card>
        <Card title="Memory">
          <Gauge label={snapshot.mem_pressure} value={snapshot.mem_used_percent} display={`${snapshot.mem_used_percent.toFixed(0)}% used`} tone={memTone} />
        </Card>
        <Card title="Disk">
          <Gauge label="Used" value={diskUsed} display={`${formatGb(snapshot.disk_free_gb)} free`} tone={diskTone} />
        </Card>
      </div>
      <Card title="Recent samples">
        <div className="grid gap-4 md:grid-cols-3">
          <Sparkline label="CPU" stroke="#0A84FF" values={snapshot.history.map((point) => point.cpu_percent)} />
          <Sparkline label="Memory" stroke="#30D158" values={snapshot.history.map((point) => point.mem_used_percent)} />
          <Sparkline label="Disk free GB" stroke="#64D2FF" values={snapshot.history.map((point) => point.disk_free_gb)} />
        </div>
      </Card>
      <div className="grid gap-4 lg:grid-cols-2">
        <Card title="Slots">
          <dl className="grid grid-cols-2 gap-3 text-sm">
            <Stat label="Active" value={`${snapshot.active_slots}`} />
            <Stat label="Idle" value={`${snapshot.idle_slots}`} />
            <Stat label="Free slots" value={`${snapshot.free_slots}`} />
            <Stat label="Cap" value={`${snapshot.concurrency_cap}/${snapshot.max_concurrent}`} />
          </dl>
          <p className="mt-3 text-xs text-zinc-500">
            Overflow label <span className="font-medium text-zinc-800 dark:text-zinc-200">{snapshot.overflow_label}</span>
          </p>
        </Card>
        <Card title="Today's jobs">
          <div className="flex h-3 overflow-hidden rounded-full bg-zinc-100 dark:bg-zinc-800">
            {parts.map((part) => (
              <div
                key={part.label}
                style={{ width: `${totalJobs ? (part.value / totalJobs) * 100 : 0}%`, background: part.color }}
              />
            ))}
          </div>
          <ul className="mt-3 space-y-1 text-sm">
            {parts.map((part) => (
              <li key={part.label} className="flex justify-between">
                <span className="text-zinc-500">{part.label}</span>
                <span className="tabular-nums font-medium">{part.value}</span>
              </li>
            ))}
          </ul>
        </Card>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button
          testId="pause-toggle"
          onClick={() => {
            run(snapshot, onSnapshot, snapshot.manual_pause || snapshot.draining ? resumeRunners() : pauseRunners());
          }}
        >
          {snapshot.manual_pause || snapshot.draining ? "Resume" : "Pause"}
        </Button>
        <Button
          tone="danger"
          testId="emergency-drain"
          onClick={() => {
            run(snapshot, onSnapshot, emergencyDrain());
          }}
        >
          Emergency Drain
        </Button>
        <Button
          tone="primary"
          testId="sync-now"
          onClick={() => {
            run(snapshot, onSnapshot, syncNow());
          }}
        >
          Sync Now
        </Button>
      </div>
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-xl bg-zinc-50 px-3 py-2 dark:bg-zinc-950">
      <dt className="text-xs text-zinc-500">{label}</dt>
      <dd className="text-xl font-semibold tabular-nums">{value}</dd>
    </div>
  );
}

export function WorkersTab({
  snapshot,
  onSnapshot,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
}) {
  const form = useDraft(snapshot);
  const runners = form.draft.runners;
  return (
    <div className="space-y-4">
      <Card title="Running workers">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[640px] text-left text-sm">
            <thead className="text-xs uppercase tracking-wide text-zinc-500">
              <tr>
                <th className="pb-2 font-medium">Worker</th>
                <th className="pb-2 font-medium">Status</th>
                <th className="pb-2 font-medium">Job</th>
                <th className="pb-2 font-medium">Elapsed</th>
                <th className="pb-2 font-medium">Memory</th>
                <th className="pb-2" />
              </tr>
            </thead>
            <tbody>
              {snapshot.workers.length === 0 && (
                <tr>
                  <td colSpan={6} className="py-6 text-zinc-500">
                    No workers. Resume, or raise min idle, to warm a slot.
                  </td>
                </tr>
              )}
              {snapshot.workers.map((worker) => (
                <tr key={worker.id} className="border-t border-black/5 dark:border-white/10">
                  <td className="py-2 font-medium">
                    {worker.id}
                    <span className="ml-2 text-xs uppercase text-zinc-500">{worker.os}</span>
                  </td>
                  <td className="py-2 capitalize">{worker.status}</td>
                  <td className="py-2">{worker.job_name ?? "—"}</td>
                  <td className="py-2 tabular-nums">{formatDuration(worker.elapsed_sec)}</td>
                  <td className="py-2 tabular-nums">
                    {worker.memory_used_mb ? `${worker.memory_used_mb} MB` : "—"} / {worker.memory_limit_mb} MB
                  </td>
                  <td className="py-2 text-right">
                    <Button
                      testId={`restart-${worker.id}`}
                      onClick={() => {
                        run(snapshot, onSnapshot, restartWorker(worker.id));
                      }}
                    >
                      Restart
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
      <Card title="Worker settings">
        <div className="grid gap-3 md:grid-cols-2">
          <Field label="Max concurrent">
            <input className={inputClass} type="number" min={1} max={8} value={runners.max_concurrent} onChange={(event) => form.update((config) => ({ ...config, runners: { ...config.runners, max_concurrent: numberValue(event.target.value, config.runners.max_concurrent) } }))} />
          </Field>
          <Field label="Min idle">
            <input className={inputClass} type="number" min={1} value={runners.min_idle} onChange={(event) => form.update((config) => ({ ...config, runners: { ...config.runners, min_idle: numberValue(event.target.value, config.runners.min_idle) } }))} />
          </Field>
          <Field label="Max idle">
            <input className={inputClass} type="number" min={1} value={runners.max_idle} onChange={(event) => form.update((config) => ({ ...config, runners: { ...config.runners, max_idle: numberValue(event.target.value, config.runners.max_idle) } }))} />
          </Field>
          <Field label="Container memory (GB)">
            <input className={inputClass} type="number" min={1} max={12} value={runners.container_memory_gb} onChange={(event) => form.update((config) => ({ ...config, runners: { ...config.runners, container_memory_gb: numberValue(event.target.value, config.runners.container_memory_gb) } }))} />
          </Field>
          <Field label="NODE_OPTIONS heap (MB)">
            <input className={inputClass} type="number" min={512} value={runners.node_max_old_space_mb} onChange={(event) => form.update((config) => ({ ...config, runners: { ...config.runners, node_max_old_space_mb: numberValue(event.target.value, config.runners.node_max_old_space_mb) } }))} />
          </Field>
          <Field label="OS mode">
            <Segmented
              value={runners.os_mode}
              onChange={(os_mode) => form.update((config) => ({ ...config, runners: { ...config.runners, os_mode } }))}
              options={[
                { id: "linux", label: "Linux" },
                { id: "macos", label: "macOS" },
                { id: "both", label: "Both" },
              ]}
            />
          </Field>
          <Field label="Linux runtime">
            <Segmented
              value={runners.linux_runtime}
              onChange={(linux_runtime) => form.update((config) => ({ ...config, runners: { ...config.runners, linux_runtime } }))}
              options={[
                { id: "docker", label: "Docker" },
                { id: "orbstack", label: "OrbStack" },
              ]}
            />
          </Field>
        </div>
        <p className="mt-3 text-xs text-zinc-500">
          Warm idle workers stay at min idle. Max idle is the ceiling, and total workers never exceed max concurrent. Each Linux container is ephemeral, memory-capped, and gets NODE_OPTIONS=--max-old-space-size={runners.node_max_old_space_mb}.
        </p>
        <div className="mt-3">
          <Button
            tone="primary"
            testId="save-workers"
            disabled={!form.dirty}
            onClick={() => {
              run(snapshot, onSnapshot, saveConfig(form.draft), () => form.setDirty(false));
            }}
          >
            Save worker settings
          </Button>
        </div>
      </Card>
    </div>
  );
}

const KIND_COLOR: Record<string, string> = {
  pnpm: "#0A84FF",
  npm: "#CB3837",
  yarn: "#2C8EBB",
  next: "#5E5CE6",
  cargo: "#E6A817",
  go: "#00ADD8",
  pip: "#3776AB",
  derived_data: "#FF9F0A",
  homebrew: "#FBB040",
  cocoapods: "#EE3E3A",
  spm: "#F05138",
  logs: "#8E8E93",
  other: "#AEAEB2",
};

export function CacheTab({
  snapshot,
  onSnapshot,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
}) {
  const form = useDraft(snapshot);
  const [selected, setSelected] = useState<string[]>([]);
  const ratio = snapshot.cache.max_bytes > 0 ? Math.min(100, (snapshot.cache.total_bytes / snapshot.cache.max_bytes) * 100) : 0;
  const total = snapshot.cache.total_bytes || 1;
  return (
    <div className="space-y-4">
      <Card title="Shared cache">
        <div className="mb-2 flex justify-between text-sm">
          <span className="tabular-nums">{formatBytes(snapshot.cache.total_bytes)}</span>
          <span className="text-zinc-500">of {snapshot.config.cache.max_total_gb} GB</span>
        </div>
        <div className="flex h-3 overflow-hidden rounded-full bg-zinc-100 dark:bg-zinc-800">
          {snapshot.cache.groups.map((group) => (
            <div key={group.kind} style={{ width: `${(group.bytes / total) * 100}%`, background: KIND_COLOR[group.kind] ?? KIND_COLOR.other }} />
          ))}
        </div>
        <p className="mt-2 text-xs text-zinc-500">{ratio.toFixed(0)}% of the budget · last LRU cleanup {formatClock(snapshot.cache.last_cleanup_unix ?? 0)}</p>
        <ul className="mt-3 flex flex-wrap gap-2 text-xs">
          {snapshot.cache.groups.map((group) => (
            <li key={group.kind} className="rounded-full bg-zinc-100 px-2 py-1 dark:bg-zinc-800">
              <span className="mr-1 inline-block h-2 w-2 rounded-full" style={{ background: KIND_COLOR[group.kind] ?? KIND_COLOR.other }} />
              {group.kind} · {formatBytes(group.bytes)}
            </li>
          ))}
        </ul>
      </Card>
      <Card title="Entries">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[640px] text-left text-sm">
            <thead className="text-xs uppercase tracking-wide text-zinc-500">
              <tr>
                <th className="pb-2" />
                <th className="pb-2 font-medium">Kind</th>
                <th className="pb-2 font-medium">Path</th>
                <th className="pb-2 font-medium">Size</th>
                <th className="pb-2 font-medium">Last access</th>
              </tr>
            </thead>
            <tbody>
              {snapshot.cache.entries.map((entry) => (
                <tr key={entry.path} className="border-t border-black/5 dark:border-white/10">
                  <td className="py-2">
                    <input
                      type="checkbox"
                      aria-label={`Select ${entry.path}`}
                      disabled={entry.locked}
                      checked={selected.includes(entry.path)}
                      onChange={(event) => {
                        setSelected((current) =>
                          event.target.checked ? [...current, entry.path] : current.filter((path) => path !== entry.path),
                        );
                      }}
                    />
                  </td>
                  <td className="py-2 capitalize">{entry.kind}{entry.locked ? " · locked" : ""}</td>
                  <td className="max-w-[280px] truncate py-2 font-mono text-xs">{entry.path}</td>
                  <td className="py-2 tabular-nums">{formatBytes(entry.size_bytes)}</td>
                  <td className="py-2">{formatClock(entry.last_access_unix)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            testId="evict-selected"
            disabled={selected.length === 0}
            onClick={() => {
              run(snapshot, onSnapshot, evictCache(selected), () => setSelected([]));
            }}
          >
            Evict selected
          </Button>
          <Button
            tone="primary"
            testId="cleanup-cache"
            onClick={() => {
              run(snapshot, onSnapshot, cleanupCache());
            }}
          >
            Run LRU cleanup now
          </Button>
        </div>
      </Card>
      <Card title="Cache limits">
        <div className="grid gap-3 md:grid-cols-2">
          <NumberField label="Max total GB" value={form.draft.cache.max_total_gb} onChange={(value) => form.update((config) => ({ ...config, cache: { ...config.cache, max_total_gb: value } }))} />
          <NumberField label="Free-space watermark GB" value={form.draft.cache.disk_free_watermark_gb} onChange={(value) => form.update((config) => ({ ...config, cache: { ...config.cache, disk_free_watermark_gb: value } }))} />
          <NumberField label="Hard floor GB" value={form.draft.cache.disk_hard_floor_gb} onChange={(value) => form.update((config) => ({ ...config, cache: { ...config.cache, disk_hard_floor_gb: value } }))} />
          <NumberField label="Max age days" value={form.draft.cache.max_age_days} onChange={(value) => form.update((config) => ({ ...config, cache: { ...config.cache, max_age_days: value } }))} />
        </div>
        <div className="mt-3">
          <Button
            tone="primary"
            testId="save-cache"
            disabled={!form.dirty}
            onClick={() => {
              run(snapshot, onSnapshot, saveConfig(form.draft), () => form.setDirty(false));
            }}
          >
            Save cache settings
          </Button>
        </div>
      </Card>
    </div>
  );
}

export function RouterTab({
  snapshot,
  onSnapshot,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
}) {
  const form = useDraft(snapshot);
  const [copied, setCopied] = useState(false);
  const [pat, setPat] = useState("");
  const [appKey, setAppKey] = useState("");
  const [draftProvider, setDraftProvider] = useState<Provider>({
    name: "",
    kind: "label",
    label: "",
    monthly_cap_percent: null,
  });
  const billing = snapshot.billing_percent ?? 0;
  const yaml = routeYaml(form.draft);
  const cap = useMemo(() => {
    const free = form.draft.providers.find((provider) => provider.kind === "github_free");
    return free?.monthly_cap_percent ?? 80;
  }, [form.draft.providers]);

  function move(index: number, direction: -1 | 1) {
    form.update((config) => {
      const providers = [...config.providers];
      const target = index + direction;
      if (target < 0 || target >= providers.length) return config;
      const [item] = providers.splice(index, 1);
      providers.splice(target, 0, item);
      return { ...config, providers };
    });
  }

  return (
    <div className="space-y-4">
      <Card title="Provider priority">
        <ol className="space-y-2">
          {form.draft.providers.map((provider, index) => (
            <li key={`${provider.label}-${index}`} className="flex flex-wrap items-center gap-2 rounded-xl bg-zinc-50 px-3 py-2 text-sm dark:bg-zinc-950">
              <span className="w-5 tabular-nums text-zinc-500">{index + 1}</span>
              <span className="min-w-28 font-medium">{provider.name}</span>
              <span className="rounded-full bg-white px-2 py-0.5 text-xs uppercase text-zinc-500 dark:bg-zinc-900">{provider.kind}</span>
              <code className="text-xs">{provider.label}</code>
              {provider.monthly_cap_percent != null && <span className="text-xs text-zinc-500">cap {provider.monthly_cap_percent}%</span>}
              <span className="ml-auto flex gap-1">
                <Button testId={`provider-up-${index}`} onClick={() => move(index, -1)}>Up</Button>
                <Button testId={`provider-down-${index}`} onClick={() => move(index, 1)}>Down</Button>
                <Button
                  tone="danger"
                  onClick={() => form.update((config) => ({ ...config, providers: config.providers.filter((_, item) => item !== index) }))}
                >
                  Remove
                </Button>
              </span>
            </li>
          ))}
        </ol>
        <div className="mt-4 grid gap-3 md:grid-cols-4">
          <Field label="Name">
            <input className={inputClass} value={draftProvider.name} onChange={(event) => setDraftProvider({ ...draftProvider, name: event.target.value })} />
          </Field>
          <Field label="Kind">
            <select
              className={inputClass}
              value={draftProvider.kind}
              onChange={(event) => setDraftProvider({ ...draftProvider, kind: event.target.value as ProviderKind })}
            >
              <option value="local">local</option>
              <option value="github_free">github_free</option>
              <option value="label">label</option>
            </select>
          </Field>
          <Field label="runs-on label">
            <input className={inputClass} value={draftProvider.label} onChange={(event) => setDraftProvider({ ...draftProvider, label: event.target.value })} />
          </Field>
          <Field label="Monthly cap %">
            <input
              className={inputClass}
              type="number"
              value={draftProvider.monthly_cap_percent ?? ""}
              placeholder="optional"
              onChange={(event) =>
                setDraftProvider({
                  ...draftProvider,
                  monthly_cap_percent: event.target.value === "" ? null : Number(event.target.value),
                })
              }
            />
          </Field>
        </div>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            testId="add-provider"
            onClick={() => {
              if (!draftProvider.name.trim() || !draftProvider.label.trim()) return;
              form.update((config) => ({ ...config, providers: [...config.providers, draftProvider] }));
              setDraftProvider({ name: "", kind: "label", label: "", monthly_cap_percent: null });
            }}
          >
            Add provider
          </Button>
          <Button
            tone="primary"
            testId="save-router"
            disabled={!form.dirty}
            onClick={() => {
              run(snapshot, onSnapshot, saveConfig(form.draft), () => form.setDirty(false));
            }}
          >
            Save routing
          </Button>
        </div>
      </Card>
      <div className="grid gap-4 lg:grid-cols-2">
        <Card title="GitHub included minutes">
          <Gauge
            label={snapshot.billing_note ?? `cap ${cap}%`}
            value={billing}
            display={
              snapshot.billing_used_minutes != null
                ? `${Math.round(snapshot.billing_used_minutes)} / ${Math.round(snapshot.billing_included_minutes ?? 0)} min`
                : "Usage unavailable"
            }
            tone={billing >= cap ? "orange" : "green"}
          />
          <p className="mt-2 text-xs text-zinc-500">
            While usage stays under the GitHub Free cap, overflow uses that label. At the cap, the next label provider takes over. No third-party API key is required.
          </p>
        </Card>
        <Card title="GitHub credentials">
          <p className="mb-3 text-xs text-zinc-500">
            PAT and the GitHub App private key are stored in the macOS Keychain, never in config.toml.
            {" "}
            {snapshot.credentials.pat_configured ? "PAT stored." : "PAT missing."}
            {" "}
            {snapshot.credentials.app_key_configured ? "App key stored." : "App key missing."}
          </p>
          <div className="grid gap-3">
            <Field label="Auth mode">
              <Segmented
                value={form.draft.github.auth_mode}
                onChange={(auth_mode) => form.update((config) => ({ ...config, github: { ...config.github, auth_mode } }))}
                options={[
                  { id: "github_app", label: "GitHub App" },
                  { id: "pat", label: "PAT" },
                ]}
              />
            </Field>
            <Field label="App ID">
              <input className={inputClass} value={form.draft.github.app_id} onChange={(event) => form.update((config) => ({ ...config, github: { ...config.github, app_id: event.target.value } }))} />
            </Field>
            <Field label="Installation ID">
              <input className={inputClass} value={form.draft.github.installation_id} onChange={(event) => form.update((config) => ({ ...config, github: { ...config.github, installation_id: event.target.value } }))} />
            </Field>
            <Field label="Personal access token">
              <input className={inputClass} type="password" autoComplete="off" value={pat} placeholder={snapshot.credentials.pat_configured ? "Stored in Keychain" : "github_pat_…"} onChange={(event) => setPat(event.target.value)} />
            </Field>
            <Field label="GitHub App private key">
              <textarea className={`${inputClass} min-h-24 font-mono text-xs`} value={appKey} placeholder={snapshot.credentials.app_key_configured ? "Stored in Keychain" : "-----BEGIN PRIVATE KEY-----"} onChange={(event) => setAppKey(event.target.value)} />
            </Field>
          </div>
          <div className="mt-3">
            <Button
              tone="primary"
              testId="save-credentials"
              onClick={() => {
                run(
                  snapshot,
                  onSnapshot,
                  (async () => {
                    let next = await saveConfig(form.draft);
                    if (pat.trim()) next = await setSecret("github_pat", pat.trim());
                    if (appKey.trim()) next = await setSecret("github_app_private_key", appKey.trim());
                    return next;
                  })(),
                  () => {
                    setPat("");
                    setAppKey("");
                    form.setDirty(false);
                  },
                );
              }}
            >
              Save credentials
            </Button>
          </div>
        </Card>
      </div>
      <Card title="MINIRUNNER_STATE">
        <pre className="overflow-x-auto rounded-xl bg-zinc-950 p-3 text-xs text-zinc-100">{snapshot.state_json}</pre>
        <ul className="mt-3 max-h-48 space-y-2 overflow-auto text-sm">
          {snapshot.sync_history.slice().reverse().map((entry) => (
            <li key={`${entry.at_unix}-${entry.reason}-${entry.free_slots}`} className="flex justify-between gap-3 border-b border-black/5 py-1 dark:border-white/10">
              <span>
                <span className={entry.ok ? "text-emerald-600" : "text-red-500"}>{entry.ok ? "ok" : "failed"}</span>
                {" "}
                {entry.reason} · free {entry.free_slots} · {entry.overflow_label}
              </span>
              <span className="text-zinc-500">{formatClock(entry.at_unix)}</span>
            </li>
          ))}
        </ul>
      </Card>
      <Card
        title="Route job"
        action={
          <Button
            testId="copy-yaml"
            onClick={() => {
              void copyText(yaml).then((ok) => {
                setCopied(ok);
                window.setTimeout(() => setCopied(false), 1600);
              });
            }}
          >
            {copied ? "Copied" : "Copy YAML"}
          </Button>
        }
      >
        <pre data-testid="route-yaml" className="max-h-80 overflow-auto rounded-xl bg-zinc-950 p-3 text-xs leading-relaxed text-zinc-100">{yaml}</pre>
      </Card>
    </div>
  );
}

function NumberField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <Field label={label}>
      <input className={inputClass} type="number" value={value} onChange={(event) => onChange(numberValue(event.target.value, value))} />
    </Field>
  );
}

function numberValue(raw: string, fallback: number): number {
  const parsed = Number(raw);
  return Number.isFinite(parsed) ? parsed : fallback;
}
