import { useEffect, useState } from "react";
import { getSnapshot, isTauri, listenSnapshot } from "./lib/api";
import { OnboardingWizard } from "./setup";
import { CacheTab, OverviewTab, RouterTab, WorkersTab } from "./tabs";
import type { Snapshot, TabId } from "./types";

const TABS: { id: TabId; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "workers", label: "Workers" },
  { id: "cache", label: "Cache" },
  { id: "router", label: "Router" },
];

type Theme = "system" | "light" | "dark";

function applyTheme(theme: Theme) {
  const dark =
    theme === "dark" ||
    (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.classList.toggle("dark", dark);
}

export default function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [tab, setTab] = useState<TabId>("overview");
  const [theme, setTheme] = useState<Theme>(() => {
    const stored = localStorage.getItem("minirunner-theme");
    return stored === "light" || stored === "dark" || stored === "system" ? stored : "system";
  });
  const [error, setError] = useState<string | null>(null);
  const [wizardOpen, setWizardOpen] = useState(false);
  const preview = !isTauri();
  const showWizard = Boolean(snapshot && (!snapshot.config.onboarding_completed || wizardOpen));

  useEffect(() => {
    applyTheme(theme);
    localStorage.setItem("minirunner-theme", theme);
  }, [theme]);

  useEffect(() => {
    let stop = false;
    let unlisten: () => void = () => undefined;
    void getSnapshot()
      .then((next) => {
        if (!stop) setSnapshot(next);
      })
      .catch((reason: unknown) => {
        if (!stop) setError(reason instanceof Error ? reason.message : String(reason));
      });
    void listenSnapshot((next) => setSnapshot(next)).then((done) => {
      unlisten = done;
    });
    const timer = window.setInterval(() => {
      if (preview) {
        void getSnapshot().then(setSnapshot);
      }
    }, 2000);
    return () => {
      stop = true;
      unlisten();
      window.clearInterval(timer);
    };
  }, [preview]);

  if (showWizard && snapshot) {
    return (
      <OnboardingWizard
        snapshot={snapshot}
        onSnapshot={setSnapshot}
        canClose={snapshot.config.onboarding_completed}
        onClose={() => setWizardOpen(false)}
      />
    );
  }

  return (
    <div data-testid="app" className="flex h-full bg-[#ececee] text-zinc-900 dark:bg-[#0e0e10] dark:text-zinc-100">
      <aside className="hidden w-56 shrink-0 flex-col border-r border-black/10 bg-white/80 p-4 dark:border-white/10 dark:bg-white/5 md:flex">
        <div className="mb-6 flex items-center gap-3">
          <div className="grid h-10 w-10 place-items-center rounded-2xl bg-[#0A84FF] text-lg font-semibold text-white">M</div>
          <div>
            <p className="text-sm font-semibold">MiniRunner</p>
            <p className="text-xs text-zinc-500">{preview ? "Preview" : "Menu bar"}</p>
          </div>
        </div>
        <nav className="space-y-1">
          {TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              data-testid={`tab-${item.id}`}
              onClick={() => setTab(item.id)}
              className={`w-full rounded-xl px-3 py-2 text-left text-sm ${
                tab === item.id ? "bg-[#0A84FF] text-white" : "text-zinc-600 hover:bg-black/5 dark:text-zinc-300 dark:hover:bg-white/10"
              }`}
            >
              {item.label}
            </button>
          ))}
        </nav>
        <div className="mt-auto rounded-2xl bg-zinc-100 p-3 text-xs leading-relaxed text-zinc-600 dark:bg-zinc-900 dark:text-zinc-400">
          Private repositories only. Closing this window unloads the dashboard. The menu bar keeps running.
        </div>
      </aside>
      <main className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center justify-between gap-3 border-b border-black/10 px-4 py-3 dark:border-white/10">
          <div>
            <h1 className="text-base font-semibold">{TABS.find((item) => item.id === tab)?.label}</h1>
            <p className="text-xs text-zinc-500">
              {snapshot ? `${snapshot.active_slots + snapshot.idle_slots}/${snapshot.max_concurrent} workers · free ${snapshot.free_slots}` : "Loading"}
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              data-testid="open-setup-wizard"
              className="rounded-xl bg-zinc-100 px-3 py-2 text-sm dark:bg-zinc-800"
              onClick={() => setWizardOpen(true)}
            >
              <span className="font-medium">Setup Wizard</span>
              <span className="ml-2 text-zinc-500">초기 설정 다시 열기</span>
            </button>
            <label className="text-xs text-zinc-500">
              Theme
              <select
                aria-label="Theme"
                className="ml-2 rounded-lg border border-black/10 bg-white px-2 py-1 text-sm dark:border-white/10 dark:bg-zinc-900"
                value={theme}
                onChange={(event) => setTheme(event.target.value as Theme)}
              >
                <option value="system">System</option>
                <option value="light">Light</option>
                <option value="dark">Dark</option>
              </select>
            </label>
          </div>
        </header>
        <nav className="flex gap-2 overflow-auto border-b border-black/10 px-3 py-2 md:hidden dark:border-white/10">
          {TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              data-testid={`tab-mobile-${item.id}`}
              onClick={() => setTab(item.id)}
              className={`rounded-full px-3 py-1 text-sm ${tab === item.id ? "bg-[#0A84FF] text-white" : "bg-white dark:bg-zinc-900"}`}
            >
              {item.label}
            </button>
          ))}
        </nav>
        <div className="flex-1 overflow-auto p-4 md:p-6">
          {(error || snapshot?.last_error) && (
            <div className="mb-4 rounded-2xl border border-red-500/30 bg-red-500/10 px-4 py-3 text-sm text-red-700 dark:text-red-300">
              {error ?? snapshot?.last_error}
            </div>
          )}
          {!snapshot && <p className="text-sm text-zinc-500">Loading MiniRunner…</p>}
          {snapshot && tab === "overview" && <OverviewTab snapshot={snapshot} onSnapshot={setSnapshot} />}
          {snapshot && tab === "workers" && <WorkersTab snapshot={snapshot} onSnapshot={setSnapshot} />}
          {snapshot && tab === "cache" && <CacheTab snapshot={snapshot} onSnapshot={setSnapshot} />}
          {snapshot && tab === "router" && <RouterTab snapshot={snapshot} onSnapshot={setSnapshot} />}
        </div>
      </main>
    </div>
  );
}
