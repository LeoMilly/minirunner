import { useEffect, useState } from "react";
import { Button, Card, Field, Segmented, inputClass } from "./components";
import {
  checkEnvironment,
  detectInstallation,
  launchAgentStatus,
  saveConfig,
  setLaunchAgent,
  setSecret,
  startGithubManifest,
  testGithubConnection,
} from "./lib/api";
import { copyText } from "./lib/format";
import { routeYaml } from "./lib/yaml";
import type {
  AppConfig,
  ConnectionReport,
  EnvironmentReport,
  LaunchAgentStatus,
  ManifestFlowResult,
  Snapshot,
} from "./types";

function errorText(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return "MiniRunner command failed";
}

function healthClass(health: string): string {
  if (health === "ok") return "border-emerald-500/40 bg-emerald-500/10";
  if (health === "bad") return "border-red-500/40 bg-red-500/10";
  return "border-amber-500/40 bg-amber-500/10";
}

export function LaunchAgentCard() {
  const [status, setStatus] = useState<LaunchAgentStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let stop = false;
    void launchAgentStatus()
      .then((next) => {
        if (!stop) setStatus(next);
      })
      .catch((reason: unknown) => {
        if (!stop) setError(errorText(reason));
      });
    return () => {
      stop = true;
    };
  }, []);

  const loaded = Boolean(status?.loaded);
  const pill = !status
    ? "Checking"
    : !status.supported
      ? "macOS only"
      : loaded
        ? "KeepAlive on"
        : status.plist_present
          ? "Installed, not loaded"
          : "Off";

  return (
    <Card
      title="Auto-restart"
      testId="launch-agent-card"
      action={
        <span
          data-testid="launch-agent-status"
          className={`rounded-full px-2.5 py-1 text-xs font-medium ${
            loaded ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300" : "bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300"
          }`}
        >
          {pill}
        </span>
      }
    >
      <p className="text-sm text-zinc-600 dark:text-zinc-300">
        Keep MiniRunner running after login and if it quits. This writes{" "}
        <code className="text-xs">~/Library/LaunchAgents/com.minirunner.app.plist</code> with{" "}
        <code className="text-xs">KeepAlive</code> and registers it with launchctl. No Terminal needed.
      </p>
      {status?.detail && <p className="mt-2 text-xs text-zinc-500">{status.detail}</p>}
      {error && <p className="mt-2 text-sm text-red-600">{error}</p>}
      <div className="mt-3">
        <Button
          testId="launch-agent-toggle"
          tone={loaded ? "secondary" : "primary"}
          disabled={busy || status?.supported === false}
          onClick={() => {
            setBusy(true);
            setError(null);
            void setLaunchAgent(!loaded)
              .then(setStatus)
              .catch((reason: unknown) => setError(errorText(reason)))
              .finally(() => setBusy(false));
          }}
        >
          {loaded ? "Turn off auto-restart" : "Turn on auto-restart"}
        </Button>
      </div>
    </Card>
  );
}

export function GithubConnect({
  snapshot,
  onSnapshot,
  github,
  onGithub,
  persist,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
  github: AppConfig["github"];
  onGithub: (github: AppConfig["github"]) => void;
  persist: (github: AppConfig["github"]) => Promise<Snapshot>;
}) {
  const [pat, setPat] = useState("");
  const [appKey, setAppKey] = useState("");
  const [showPat, setShowPat] = useState(false);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState("Ready to connect.");
  const [flow, setFlow] = useState<ManifestFlowResult | null>(null);
  const [report, setReport] = useState<ConnectionReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  function patch(partial: Partial<AppConfig["github"]>) {
    onGithub({ ...github, ...partial });
  }

  async function connect() {
    setBusy(true);
    setError(null);
    setReport(null);
    try {
      const result = await startGithubManifest(github.scope, github.target, (event) => {
        setProgress(event.detail);
      });
      setFlow(result);
      onSnapshot(result.snapshot);
      onGithub(result.snapshot.config.github);
    } catch (reason) {
      setError(errorText(reason));
      setProgress(errorText(reason));
    } finally {
      setBusy(false);
    }
  }

  async function detect() {
    setBusy(true);
    setError(null);
    try {
      const found = await detectInstallation();
      setProgress(
        found.exact
          ? `Installation ${found.installation_id} matches ${found.account_login}.`
          : `Using the only installation ${found.installation_id} (${found.account_login}). Confirm it belongs to this target.`,
      );
      onSnapshot(found.snapshot);
      onGithub(found.snapshot.config.github);
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setBusy(false);
    }
  }

  async function testConnection() {
    setBusy(true);
    setError(null);
    try {
      let current = snapshot;
      if (pat.trim()) current = await setSecret("github_pat", pat.trim());
      if (appKey.trim()) current = await setSecret("github_app_private_key", appKey.trim());
      current = await persist(github);
      onSnapshot(current);
      setPat("");
      setAppKey("");
      setReport(await testGithubConnection());
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-3">
      <p className="text-xs text-zinc-500">
        The one-click flow creates a private GitHub App on this Mac. The private key goes to the Keychain. App id and installation id stay in config.toml.
        {" "}
        {snapshot.credentials.app_key_configured ? "App key stored." : "App key missing."}
        {" "}
        {snapshot.credentials.pat_configured ? "PAT stored." : "PAT missing."}
      </p>
      <div className="grid gap-3 md:grid-cols-2">
        <Field label="Scope">
          <Segmented
            testId="github-scope"
            value={github.scope}
            onChange={(scope) => patch({ scope })}
            options={[
              { id: "org", label: "Organization" },
              { id: "repo", label: "Repository" },
            ]}
          />
        </Field>
        <Field label={github.scope === "org" ? "Organization" : "owner/repo"}>
          <input
            data-testid="github-target"
            className={inputClass}
            value={github.target}
            onChange={(event) => patch({ target: event.target.value })}
            placeholder={github.scope === "org" ? "acme" : "acme/private-web"}
          />
        </Field>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button tone="primary" testId="manifest-start" disabled={busy} onClick={() => void connect()}>
          GitHub 원클릭 연결 (App Manifest)
        </Button>
        <Button testId="connection-test" disabled={busy} onClick={() => void testConnection()}>
          연결 테스트
        </Button>
        <Button testId="detect-installation" disabled={busy} onClick={() => void detect()}>
          Detect installation
        </Button>
      </div>
      <p data-testid="manifest-status" className="text-sm text-zinc-600 dark:text-zinc-300">
        {progress}
      </p>
      {flow && (
        <p className="text-sm">
          <a data-testid="install-app" className="text-[#0A84FF] underline" href={flow.install_url} target="_blank" rel="noreferrer">
            Install {flow.slug} on the private target
          </a>
        </p>
      )}
      {(github.app_id || github.installation_id) && (
        <p data-testid="github-ids" className="text-xs text-zinc-500">
          App ID {github.app_id || "—"} · Installation ID {github.installation_id || "—"}
        </p>
      )}
      {report && (
        <div data-testid="connection-result" className="space-y-2 rounded-xl bg-zinc-50 p-3 dark:bg-zinc-950">
          <p className={`text-sm font-medium ${report.rejected_public || !report.auth_ok ? "text-red-600" : "text-emerald-700 dark:text-emerald-300"}`}>
            {report.summary}
          </p>
          <ul className="space-y-1 text-sm">
            {report.checks.map((check) => (
              <li key={check.name} className="flex flex-wrap justify-between gap-2">
                <span>
                  <span className={check.ok ? "text-emerald-600" : "text-red-500"}>{check.ok ? "OK" : "Failed"}</span>
                  {" "}
                  {check.name}
                </span>
                <span className="text-xs text-zinc-500">{check.detail}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {error && <p className="text-sm text-red-600">{error}</p>}
      <button
        type="button"
        data-testid="pat-toggle"
        className="text-sm font-medium text-[#0A84FF]"
        onClick={() => setShowPat((open) => !open)}
      >
        Fine-grained PAT 직접 입력
      </button>
      {showPat && (
        <div data-testid="pat-panel" className="space-y-3 rounded-xl border border-black/10 p-3 dark:border-white/10">
          <p className="text-xs text-zinc-500">
            Create a fine-grained token for the private repository or organization only.{" "}
            <a className="text-[#0A84FF] underline" href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noreferrer">
              Open GitHub token settings
            </a>
          </p>
          <ul className="list-disc space-y-1 pl-5 text-xs text-zinc-600 dark:text-zinc-300">
            <li>Administration — Read and write, so MiniRunner can register JIT runners.</li>
            <li>Actions variables — Read and write, so MiniRunner can publish MINIRUNNER_STATE.</li>
            <li>Metadata — Read. GitHub includes this on every fine-grained token.</li>
          </ul>
          <Field label="Auth mode">
            <Segmented
              value={github.auth_mode}
              onChange={(auth_mode) => patch({ auth_mode })}
              options={[
                { id: "github_app", label: "GitHub App" },
                { id: "pat", label: "PAT" },
              ]}
            />
          </Field>
          <div className="grid gap-3 md:grid-cols-2">
            <Field label="App ID">
              <input className={inputClass} value={github.app_id} onChange={(event) => patch({ app_id: event.target.value })} />
            </Field>
            <Field label="Installation ID">
              <input className={inputClass} value={github.installation_id} onChange={(event) => patch({ installation_id: event.target.value })} />
            </Field>
          </div>
          <Field label="Personal access token">
            <input
              data-testid="pat-input"
              className={inputClass}
              type="password"
              autoComplete="off"
              value={pat}
              placeholder={snapshot.credentials.pat_configured ? "Stored in Keychain" : "github_pat_…"}
              onChange={(event) => setPat(event.target.value)}
            />
          </Field>
          <Field label="GitHub App private key">
            <textarea
              className={`${inputClass} min-h-24 font-mono text-xs`}
              value={appKey}
              placeholder={snapshot.credentials.app_key_configured ? "Stored in Keychain" : "-----BEGIN PRIVATE KEY-----"}
              onChange={(event) => setAppKey(event.target.value)}
            />
          </Field>
          <Button
            testId="save-credentials"
            tone="primary"
            disabled={busy}
            onClick={() => void testConnection()}
          >
            Save credentials and test
          </Button>
        </div>
      )}
    </div>
  );
}

const STEPS = [
  "Environment",
  "GitHub",
  "Workers",
  "Workflow",
];

export function OnboardingWizard({
  snapshot,
  onSnapshot,
  canClose,
  onClose,
}: {
  snapshot: Snapshot;
  onSnapshot: (snapshot: Snapshot) => void;
  canClose: boolean;
  onClose: () => void;
}) {
  const [step, setStep] = useState(1);
  const [draft, setDraft] = useState<AppConfig>(snapshot.config);
  const [environment, setEnvironment] = useState<EnvironmentReport | null>(null);
  const [envError, setEnvError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [preset, setPreset] = useState("mac-mini");

  useEffect(() => {
    let stop = false;
    void checkEnvironment()
      .then((report) => {
        if (!stop) setEnvironment(report);
      })
      .catch((reason: unknown) => {
        if (!stop) setEnvError(errorText(reason));
      });
    return () => {
      stop = true;
    };
  }, []);

  function applyPreset(id: string) {
    setPreset(id);
    setDraft((current) => {
      if (id === "light") {
        return {
          ...current,
          runners: {
            ...current.runners,
            os_mode: "linux",
            linux_runtime: "docker",
            max_concurrent: 1,
            container_memory_gb: 4,
            min_idle: 1,
            max_idle: 1,
            node_max_old_space_mb: 2048,
          },
          cache: { ...current.cache, max_total_gb: 15 },
        };
      }
      return {
        ...current,
        runners: {
          ...current.runners,
          os_mode: "linux",
          linux_runtime: id === "orbstack" ? "orbstack" : "docker",
          max_concurrent: 2,
          container_memory_gb: 6,
          min_idle: 1,
          max_idle: 2,
          node_max_old_space_mb: 4096,
        },
        cache: {
          ...current.cache,
          max_total_gb: 30,
          disk_free_watermark_gb: 25,
          disk_hard_floor_gb: 12,
          max_age_days: 14,
        },
      };
    });
  }

  const yaml = routeYaml(draft);

  return (
    <div data-testid="onboarding" className="flex h-full flex-col bg-[#ececee] text-zinc-900 dark:bg-[#0e0e10] dark:text-zinc-100">
      <header className="flex items-center justify-between gap-3 border-b border-black/10 px-4 py-3 dark:border-white/10">
        <div>
          <p className="text-xs font-medium uppercase tracking-wide text-zinc-500">MiniRunner</p>
          <h1 className="text-lg font-semibold">Welcome. Let’s point private jobs at this Mac.</h1>
        </div>
        {canClose && (
          <Button testId="close-wizard" onClick={onClose}>
            Close
          </Button>
        )}
      </header>
      <div className="flex-1 overflow-auto px-4 py-5 pb-8 md:px-8">
        <ol className="mb-5 flex flex-wrap gap-2">
          {STEPS.map((label, index) => {
            const number = index + 1;
            const active = number === step;
            return (
              <li
                key={label}
                className={`rounded-full px-3 py-1 text-xs font-medium ${
                  active ? "bg-[#0A84FF] text-white" : "bg-white text-zinc-500 dark:bg-zinc-900"
                }`}
              >
                {number}. {label}
              </li>
            );
          })}
        </ol>
        <p data-testid="onboarding-step" data-step={step} className="mb-4 text-sm text-zinc-500">
          Step {step} of 4
        </p>
        {step === 1 && (
          <div className="space-y-4">
            <Card title="Environment check">
              <p className="mb-3 text-sm text-zinc-600 dark:text-zinc-300">
                Linux workers need Docker Desktop or OrbStack. A 16 GB Mac mini is the size this setup expects.
              </p>
              {envError && <p className="mb-3 text-sm text-red-600">{envError}</p>}
              <div className="grid gap-3 md:grid-cols-2">
                {(environment?.cards ?? []).map((card) => (
                  <article key={card.id} data-testid={`env-card-${card.id}`} className={`rounded-2xl border px-3 py-3 ${healthClass(card.health)}`}>
                    <p className="text-xs uppercase tracking-wide text-zinc-500">{card.title}</p>
                    <p className="mt-1 text-sm font-semibold capitalize">{card.health}</p>
                    <p className="mt-1 text-sm">{card.detail}</p>
                  </article>
                ))}
              </div>
              {environment?.tips.map((tip) => (
                <p key={tip} data-testid="env-tip" className="mt-3 text-sm text-amber-800 dark:text-amber-200">
                  {tip}
                </p>
              ))}
              <div className="mt-4">
                <Button
                  testId="env-recheck"
                  onClick={() => {
                    setEnvError(null);
                    void checkEnvironment({ recheck: true })
                      .then(setEnvironment)
                      .catch((reason: unknown) => setEnvError(errorText(reason)));
                  }}
                >
                  Check again
                </Button>
              </div>
            </Card>
          </div>
        )}
        {step === 2 && (
          <Card title="Connect GitHub">
            <GithubConnect
              snapshot={snapshot}
              onSnapshot={onSnapshot}
              github={draft.github}
              onGithub={(github) => setDraft((current) => ({ ...current, github }))}
              persist={async (github) => {
                const next = { ...draft, github };
                setDraft(next);
                const saved = await saveConfig(next);
                onSnapshot(saved);
                return saved;
              }}
            />
          </Card>
        )}
        {step === 3 && (
          <div className="space-y-4">
            <div className="grid gap-3 lg:grid-cols-3">
              <button
                type="button"
                data-testid="preset-mac-mini"
                onClick={() => applyPreset("mac-mini")}
                className={`rounded-2xl border p-4 text-left ${preset === "mac-mini" ? "border-[#0A84FF] bg-white dark:bg-zinc-900" : "border-black/10 bg-white/70 dark:border-white/10 dark:bg-zinc-900/60"}`}
              >
                <p className="text-sm font-semibold">16GB Mac mini Recommended</p>
                <p className="mt-1 text-xs text-zinc-500">2 slots × 6GB, Linux Docker/OrbStack, 30GB LRU cache</p>
              </button>
              <button
                type="button"
                data-testid="preset-orbstack"
                onClick={() => applyPreset("orbstack")}
                className={`rounded-2xl border p-4 text-left ${preset === "orbstack" ? "border-[#0A84FF] bg-white dark:bg-zinc-900" : "border-black/10 bg-white/70 dark:border-white/10 dark:bg-zinc-900/60"}`}
              >
                <p className="text-sm font-semibold">OrbStack</p>
                <p className="mt-1 text-xs text-zinc-500">Same 2 × 6 GB budget, Linux runtime set to OrbStack.</p>
              </button>
              <button
                type="button"
                data-testid="preset-light"
                onClick={() => applyPreset("light")}
                className={`rounded-2xl border p-4 text-left ${preset === "light" ? "border-[#0A84FF] bg-white dark:bg-zinc-900" : "border-black/10 bg-white/70 dark:border-white/10 dark:bg-zinc-900/60"}`}
              >
                <p className="text-sm font-semibold">Light</p>
                <p className="mt-1 text-xs text-zinc-500">1 slot × 4GB and a 15GB cache when RAM is tight.</p>
              </button>
            </div>
            <Card title="Workers and cache">
              <div className="grid gap-3 md:grid-cols-2">
                <Field label="Linux runtime">
                  <Segmented
                    value={draft.runners.linux_runtime}
                    onChange={(linux_runtime) =>
                      setDraft((current) => ({ ...current, runners: { ...current.runners, linux_runtime } }))
                    }
                    options={[
                      { id: "docker", label: "Docker" },
                      { id: "orbstack", label: "OrbStack" },
                    ]}
                  />
                </Field>
                <Field label="Slots">
                  <input
                    data-testid="worker-slots"
                    className={inputClass}
                    type="number"
                    value={draft.runners.max_concurrent}
                    onChange={(event) =>
                      setDraft((current) => ({
                        ...current,
                        runners: { ...current.runners, max_concurrent: Number(event.target.value) },
                      }))
                    }
                  />
                </Field>
                <Field label="Memory per slot (GB)">
                  <input
                    data-testid="worker-memory"
                    className={inputClass}
                    type="number"
                    value={draft.runners.container_memory_gb}
                    onChange={(event) =>
                      setDraft((current) => ({
                        ...current,
                        runners: { ...current.runners, container_memory_gb: Number(event.target.value) },
                      }))
                    }
                  />
                </Field>
                <Field label="LRU cache (GB)">
                  <input
                    data-testid="cache-gb"
                    className={inputClass}
                    type="number"
                    value={draft.cache.max_total_gb}
                    onChange={(event) =>
                      setDraft((current) => ({
                        ...current,
                        cache: { ...current.cache, max_total_gb: Number(event.target.value) },
                      }))
                    }
                  />
                </Field>
              </div>
            </Card>
          </div>
        )}
        {step === 4 && (
          <div className="space-y-4">
            <Card
              title="Route job"
              action={
                <Button
                  testId="copy-onboarding-yaml"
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
              <p className="mb-3 text-sm text-zinc-600 dark:text-zinc-300">
                Paste this route job into a private repository workflow. The build job should use{" "}
                <code className="text-xs">{"runs-on: ${{ needs.route.outputs.runner }}"}</code>.
              </p>
              <pre data-testid="onboarding-yaml" className="max-h-64 overflow-auto rounded-xl bg-zinc-950 p-3 text-xs leading-relaxed text-zinc-100">
                {yaml}
              </pre>
            </Card>
            <LaunchAgentCard />
            {error && (
              <p data-testid="onboarding-error" className="text-sm text-red-600">
                {error}
              </p>
            )}
            <Button
              tone="primary"
              testId="finish-onboarding"
              disabled={saving}
              onClick={() => {
                setSaving(true);
                setError(null);
                const next = { ...draft, onboarding_completed: true };
                void saveConfig(next)
                  .then((saved) => {
                    onSnapshot(saved);
                    onClose();
                  })
                  .catch((reason: unknown) => setError(errorText(reason)))
                  .finally(() => setSaving(false));
              }}
            >
              설정 완료하고 대시보드 열기
            </Button>
          </div>
        )}
      </div>
      <footer className="flex items-center justify-between gap-3 border-t border-black/10 px-4 py-3 dark:border-white/10">
        <Button testId="step-back" disabled={step === 1} onClick={() => setStep((current) => Math.max(1, current - 1))}>
          Back
        </Button>
        {step < 4 && (
          <Button tone="primary" testId="step-next" onClick={() => setStep((current) => Math.min(4, current + 1))}>
            Next
          </Button>
        )}
      </footer>
    </div>
  );
}
