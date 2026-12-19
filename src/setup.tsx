import { useEffect, useState } from "react";
import { Button, Card, Field, Logo, Segmented, inputClass } from "./components";
import { LanguageSelect, useI18n } from "./i18n";
import { localizeText } from "./i18n/phrases";
import {
  checkEnvironment,
  detectInstallation,
  installColima,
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

function errorText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return fallback;
}

function healthClass(health: string): string {
  if (health === "ok") return "border-emerald-500/40 bg-emerald-500/10";
  if (health === "bad") return "border-red-500/40 bg-red-500/10";
  return "border-amber-500/40 bg-amber-500/10";
}

export function LaunchAgentCard() {
  const { t, locale } = useI18n();
  const [status, setStatus] = useState<LaunchAgentStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const failed = t("commandFailed");

  useEffect(() => {
    let stop = false;
    void launchAgentStatus()
      .then((next) => {
        if (!stop) setStatus(next);
      })
      .catch((reason: unknown) => {
        if (!stop) setError(errorText(reason, failed));
      });
    return () => {
      stop = true;
    };
  }, [failed]);

  const loaded = Boolean(status?.loaded);
  const pill = !status
    ? t("checking")
    : !status.supported
      ? t("macosOnly")
      : loaded
        ? t("keepAliveOn")
        : status.plist_present
          ? t("installedNotLoaded")
          : t("off");

  return (
    <Card
      title={t("autoRestart")}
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
        {t("autoRestartBefore")}{" "}
        <code className="text-xs">~/Library/LaunchAgents/com.minirunner.app.plist</code> {t("autoRestartMiddle")}{" "}
        <code className="text-xs">KeepAlive</code> {t("autoRestartAfter")}
      </p>
      {status?.detail && <p className="mt-2 text-xs text-zinc-500">{localizeText(locale, status.detail)}</p>}
      {error && <p className="mt-2 text-sm text-red-600">{localizeText(locale, error)}</p>}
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
              .catch((reason: unknown) => setError(errorText(reason, failed)))
              .finally(() => setBusy(false));
          }}
        >
          {loaded ? t("turnOffRestart") : t("turnOnRestart")}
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
  const { t, locale } = useI18n();
  const [pat, setPat] = useState("");
  const [appKey, setAppKey] = useState("");
  const [showPat, setShowPat] = useState(false);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState("");
  const [flow, setFlow] = useState<ManifestFlowResult | null>(null);
  const [report, setReport] = useState<ConnectionReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const failed = t("commandFailed");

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
      setError(errorText(reason, failed));
      setProgress(errorText(reason, failed));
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
      setError(errorText(reason, failed));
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
      setError(errorText(reason, failed));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-3">
      <p className="text-xs text-zinc-500">
        {t("connectIntro")} {snapshot.credentials.app_key_configured ? t("appKeyStored") : t("appKeyMissing")}{" "}
        {snapshot.credentials.pat_configured ? t("patStored") : t("patMissing")}
      </p>
      <div className="grid gap-3 md:grid-cols-2">
        <Field label={t("scope")}>
          <Segmented
            testId="github-scope"
            value={github.scope}
            onChange={(scope) => patch({ scope })}
            options={[
              { id: "org", label: t("organization") },
              { id: "repo", label: t("repository") },
            ]}
          />
        </Field>
        <Field label={github.scope === "org" ? t("organization") : t("ownerRepo")}>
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
          {t("connectOneClick")}
        </Button>
        <Button testId="connection-test" disabled={busy} onClick={() => void testConnection()}>
          {t("testConnection")}
        </Button>
        <Button testId="detect-installation" disabled={busy} onClick={() => void detect()}>
          {t("detectInstallation")}
        </Button>
      </div>
      <p data-testid="manifest-status" className="text-sm text-zinc-600 dark:text-zinc-300">
        {progress ? localizeText(locale, progress) : t("readyToConnect")}
      </p>
      {flow && (
        <p className="text-sm">
          <a data-testid="install-app" className="text-[#0A84FF] underline" href={flow.install_url} target="_blank" rel="noreferrer">
            {t("installOnTarget", { slug: flow.slug })}
          </a>
        </p>
      )}
      {(github.app_id || github.installation_id) && (
        <p data-testid="github-ids" className="text-xs text-zinc-500">
          {t("idsLine", { app: github.app_id || "—", install: github.installation_id || "—" })}
        </p>
      )}
      {report && (
        <div data-testid="connection-result" className="space-y-2 rounded-xl bg-zinc-50 p-3 dark:bg-zinc-950">
          <p className={`text-sm font-medium ${report.rejected_public || !report.auth_ok ? "text-red-600" : "text-emerald-700 dark:text-emerald-300"}`}>
            {localizeText(locale, report.summary)}
          </p>
          <ul className="space-y-1 text-sm">
            {report.checks.map((check) => (
              <li key={check.name} className="flex flex-wrap justify-between gap-2">
                <span>
                  <span className={check.ok ? "text-emerald-600" : "text-red-500"}>{check.ok ? t("checkOk") : t("checkFailed")}</span>
                  {" "}
                  {localizeText(locale, check.name)}
                </span>
                <span className="text-xs text-zinc-500">{localizeText(locale, check.detail)}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {error && <p className="text-sm text-red-600">{localizeText(locale, error)}</p>}
      <button
        type="button"
        data-testid="pat-toggle"
        className="text-sm font-medium text-[#0A84FF]"
        onClick={() => setShowPat((open) => !open)}
      >
        {t("enterPat")}
      </button>
      {showPat && (
        <div data-testid="pat-panel" className="space-y-3 rounded-xl border border-black/10 p-3 dark:border-white/10">
          <p className="text-xs text-zinc-500">
            {t("patHelp")}{" "}
            <a className="text-[#0A84FF] underline" href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noreferrer">
              {t("openTokenSettings")}
            </a>
          </p>
          <ul className="list-disc space-y-1 pl-5 text-xs text-zinc-600 dark:text-zinc-300">
            <li>{t("patAdmin")}</li>
            <li>{t("patActions")}</li>
            <li>{t("patMetadata")}</li>
          </ul>
          <Field label={t("authMode")}>
            <Segmented
              value={github.auth_mode}
              onChange={(auth_mode) => patch({ auth_mode })}
              options={[
                { id: "github_app", label: t("githubApp") },
                { id: "pat", label: t("pat") },
              ]}
            />
          </Field>
          <div className="grid gap-3 md:grid-cols-2">
            <Field label={t("appId")}>
              <input className={inputClass} value={github.app_id} onChange={(event) => patch({ app_id: event.target.value })} />
            </Field>
            <Field label={t("installationId")}>
              <input className={inputClass} value={github.installation_id} onChange={(event) => patch({ installation_id: event.target.value })} />
            </Field>
          </div>
          <Field label={t("personalAccessToken")}>
            <input
              data-testid="pat-input"
              className={inputClass}
              type="password"
              autoComplete="off"
              value={pat}
              placeholder={snapshot.credentials.pat_configured ? t("storedInKeychain") : "github_pat_…"}
              onChange={(event) => setPat(event.target.value)}
            />
          </Field>
          <Field label={t("appPrivateKey")}>
            <textarea
              className={`${inputClass} min-h-24 font-mono text-xs`}
              value={appKey}
              placeholder={snapshot.credentials.app_key_configured ? t("storedInKeychain") : "-----BEGIN PRIVATE KEY-----"}
              onChange={(event) => setAppKey(event.target.value)}
            />
          </Field>
          <Button
            testId="save-credentials"
            tone="primary"
            disabled={busy}
            onClick={() => void testConnection()}
          >
            {t("saveCredentials")}
          </Button>
        </div>
      )}
    </div>
  );
}

const STEP_KEYS = ["stepEnvironment", "stepGithub", "stepWorkers", "stepWorkflow"] as const;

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
  const { t, locale } = useI18n();
  const [step, setStep] = useState(1);
  const [draft, setDraft] = useState<AppConfig>(snapshot.config);
  const [environment, setEnvironment] = useState<EnvironmentReport | null>(null);
  const [envError, setEnvError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [preset, setPreset] = useState("mac-mini");
  const [colimaBusy, setColimaBusy] = useState(false);
  const [colimaLog, setColimaLog] = useState<string | null>(null);
  const [colimaError, setColimaError] = useState<string | null>(null);
  const colimaReady = Boolean(environment?.cards.some((card) => card.id === "colima" && card.health === "ok"));

  useEffect(() => {
    let stop = false;
    void checkEnvironment()
      .then((report) => {
        if (!stop) setEnvironment(report);
      })
      .catch((reason: unknown) => {
        if (!stop) setEnvError(errorText(reason, "MiniRunner command failed"));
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
            linux_runtime: "colima",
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
          linux_runtime: id === "orbstack" ? "orbstack" : id === "docker" ? "docker" : "colima",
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
      <header className="flex flex-wrap items-center justify-between gap-3 border-b border-black/10 px-4 py-3 dark:border-white/10">
        <div className="flex items-center gap-3">
          <Logo className="h-11 w-11" title={t("brand")} />
          <div>
            <p className="text-xs font-medium uppercase tracking-wide text-zinc-500">MiniRunner</p>
            <h1 className="text-lg font-semibold">{t("welcome")}</h1>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <LanguageSelect />
          {canClose && (
            <Button testId="close-wizard" onClick={onClose}>
              {t("close")}
            </Button>
          )}
        </div>
      </header>
      <div className="flex-1 overflow-auto px-4 py-5 pb-8 md:px-8">
        <ol className="mb-5 flex flex-wrap gap-2">
          {STEP_KEYS.map((key, index) => {
            const number = index + 1;
            const active = number === step;
            return (
              <li
                key={key}
                className={`rounded-full px-3 py-1 text-xs font-medium ${
                  active ? "bg-[#0A84FF] text-white" : "bg-white text-zinc-500 dark:bg-zinc-900"
                }`}
              >
                {number}. {t(key)}
              </li>
            );
          })}
        </ol>
        <p data-testid="onboarding-step" data-step={step} className="mb-4 text-sm text-zinc-500">
          {t("stepOf", { step })}
        </p>
        {step === 1 && (
          <div className="space-y-4">
            <Card title={t("environmentCheck")}>
              <p className="mb-3 text-sm text-zinc-600 dark:text-zinc-300">{t("environmentBody")}</p>
              {envError && <p className="mb-3 text-sm text-red-600">{localizeText(locale, envError)}</p>}
              <div className="grid gap-3 md:grid-cols-2">
                {(environment?.cards ?? []).map((card) => (
                  <article key={card.id} data-testid={`env-card-${card.id}`} className={`rounded-2xl border px-3 py-3 ${healthClass(card.health)}`}>
                    <p className="text-xs uppercase tracking-wide text-zinc-500">
                      {card.id === "os" ? t("cardOs") : card.id === "ram" ? t("cardRam") : card.id === "disk" ? t("cardDisk") : card.title}
                    </p>
                    <p className="mt-1 text-sm font-semibold">
                      {card.health === "ok" ? t("healthOk") : card.health === "warn" ? t("healthWarn") : card.health === "bad" ? t("healthBad") : card.health}
                    </p>
                    <p className="mt-1 text-sm">{localizeText(locale, card.detail)}</p>
                  </article>
                ))}
              </div>
              {environment?.tips.map((tip) => (
                <p key={tip} data-testid="env-tip" className="mt-3 text-sm text-amber-800 dark:text-amber-200">
                  {localizeText(locale, tip)}
                </p>
              ))}
              <div className="mt-4 rounded-2xl border border-black/10 px-3 py-3 dark:border-white/10">
                <p className="text-sm font-semibold">{t("colimaSetup")}</p>
                <p className="mt-1 text-sm text-zinc-600 dark:text-zinc-300">{t("colimaSetupBody")}</p>
                {colimaError && <p className="mt-2 text-sm text-red-600">{localizeText(locale, colimaError)}</p>}
                {colimaLog && (
                  <pre data-testid="colima-log" className="mt-2 max-h-40 overflow-auto rounded-xl bg-zinc-950 p-3 text-xs leading-relaxed text-zinc-100">
                    {colimaLog}
                  </pre>
                )}
                <div className="mt-3">
                  <Button
                    tone="primary"
                    testId="install-colima"
                    disabled={colimaBusy || colimaReady}
                    onClick={() => {
                      setColimaBusy(true);
                      setColimaError(null);
                      void installColima()
                        .then((result) => {
                          setEnvironment(result.environment);
                          setColimaLog(result.log || result.detail);
                          if (!result.ok) setColimaError(result.detail);
                        })
                        .catch((reason: unknown) => setColimaError(errorText(reason, "MiniRunner command failed")))
                        .finally(() => setColimaBusy(false));
                    }}
                  >
                    {colimaBusy ? t("colimaInstalling") : colimaReady ? t("colimaReady") : t("installColima")}
                  </Button>
                </div>
              </div>
              <div className="mt-4">
                <Button
                  testId="env-recheck"
                  onClick={() => {
                    setEnvError(null);
                    void checkEnvironment({ recheck: true })
                      .then(setEnvironment)
                      .catch((reason: unknown) => setEnvError(errorText(reason, "MiniRunner command failed")));
                  }}
                >
                  {t("checkAgain")}
                </Button>
              </div>
            </Card>
          </div>
        )}
        {step === 2 && (
          <Card title={t("connectGithub")}>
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
                <p className="text-sm font-semibold">{t("presetMac")} · {t("recommended")}</p>
                <p className="mt-1 text-xs text-zinc-500">{t("presetMacBody")}</p>
              </button>
              <button
                type="button"
                data-testid="preset-orbstack"
                onClick={() => applyPreset("orbstack")}
                className={`rounded-2xl border p-4 text-left ${preset === "orbstack" ? "border-[#0A84FF] bg-white dark:bg-zinc-900" : "border-black/10 bg-white/70 dark:border-white/10 dark:bg-zinc-900/60"}`}
              >
                <p className="text-sm font-semibold">{t("presetOrb")}</p>
                <p className="mt-1 text-xs text-zinc-500">{t("presetOrbBody")}</p>
              </button>
              <button
                type="button"
                data-testid="preset-light"
                onClick={() => applyPreset("light")}
                className={`rounded-2xl border p-4 text-left ${preset === "light" ? "border-[#0A84FF] bg-white dark:bg-zinc-900" : "border-black/10 bg-white/70 dark:border-white/10 dark:bg-zinc-900/60"}`}
              >
                <p className="text-sm font-semibold">{t("presetLight")}</p>
                <p className="mt-1 text-xs text-zinc-500">{t("presetLightBody")}</p>
              </button>
            </div>
            <Card title={t("workersAndCache")}>
              <div className="grid gap-3 md:grid-cols-2">
                <Field label={t("linuxRuntime")}>
                  <Segmented
                    value={draft.runners.linux_runtime}
                    onChange={(linux_runtime) =>
                      setDraft((current) => ({ ...current, runners: { ...current.runners, linux_runtime } }))
                    }
                    options={[
                      { id: "colima", label: "Colima" },
                      { id: "docker", label: "Docker" },
                      { id: "orbstack", label: "OrbStack" },
                    ]}
                  />
                </Field>
                <Field label={t("slots")}>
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
                <Field label={t("memoryPerSlot")}>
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
                <Field label={t("lruCache")}>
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
              title={t("routeJob")}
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
                  {copied ? t("copied") : t("copyYaml")}
                </Button>
              }
            >
              <p className="mb-3 text-sm text-zinc-600 dark:text-zinc-300">{t("routeHelp")}</p>
              <pre data-testid="onboarding-yaml" className="max-h-64 overflow-auto rounded-xl bg-zinc-950 p-3 text-xs leading-relaxed text-zinc-100">
                {yaml}
              </pre>
            </Card>
            <LaunchAgentCard />
            {error && (
              <p data-testid="onboarding-error" className="text-sm text-red-600">
                {localizeText(locale, error)}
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
                  .catch((reason: unknown) => setError(errorText(reason, "MiniRunner command failed")))
                  .finally(() => setSaving(false));
              }}
            >
              {t("finishSetup")}
            </Button>
          </div>
        )}
      </div>
      <footer className="flex items-center justify-between gap-3 border-t border-black/10 px-4 py-3 dark:border-white/10">
        <Button testId="step-back" disabled={step === 1} onClick={() => setStep((current) => Math.max(1, current - 1))}>
          {t("back")}
        </Button>
        {step < 4 && (
          <Button tone="primary" testId="step-next" onClick={() => setStep((current) => Math.min(4, current + 1))}>
            {t("next")}
          </Button>
        )}
      </footer>
    </div>
  );
}
