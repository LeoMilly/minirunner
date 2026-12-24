import {
  BLACKSMITH, GITHUB, LABELS, LOCAL, githubReady, installationClient, occupied, privateRepo, settings,
} from "./github.mjs";
import { blacksmithReady } from "./blacksmith.mjs";

const SIGNAL = "/actions/variables/MINIRUNNER_MAC";
const LABEL = "/actions/variables/MINIRUNNER";
const STALE_MS = 90_000;

// Mac clocks can drift. Use the time at which GitHub acknowledged the
// heartbeat, and bind the signal to this installation and selected repo.
export function handoff(variable, name, cfg, now) {
  if (variable?.name !== "MINIRUNNER_MAC" || typeof variable.value !== "string") return null;
  const received = Date.parse(variable.updated_at);
  if (!Number.isFinite(received) || received > now.getTime()) return null;
  let mac;
  try { mac = JSON.parse(variable.value); } catch { return null; }
  if (mac?.v !== 1 || typeof mac.repo !== "string" || mac.repo.toLowerCase() !== name ||
      mac.app !== cfg.app || mac.installation !== cfg.installation ||
      !Number.isSafeInteger(mac.at) || mac.at <= 0 ||
      typeof mac.github !== "boolean" || typeof mac.blacksmith !== "boolean" ||
      !(mac.github || mac.blacksmith)) return null;
  if (mac.state === "offline" ||
      (mac.state === "online" && now.getTime() - received > STALE_MS)) return mac;
  return null;
}

async function observe(api, name, cfg, now) {
  const path = "/repos/" + name;
  if (!privateRepo(await api(path), name)) return { unverified: true };
  const signal = await api(path + SIGNAL);
  const mac = handoff(signal, name, cfg, now);
  if (!mac) return {};
  const label = await api(path + LABEL);
  if (label?.name !== "MINIRUNNER" || !LABELS.includes(label.value)) return {};
  return { candidate: { name, path, mac, signal, label } };
}

async function publish(api, cfg, item, next, now) {
  const { name, path, signal, label } = item;
  if (next === label.value) return "unchanged";
  if (!privateRepo(await api(path), name)) return "skipped";
  const current = await api(path + LABEL);
  if (current.name !== label.name || current.value !== label.value ||
      current.updated_at !== label.updated_at) return "skipped";
  // Spending and queue checks can take time. Give a recovered or paused
  // Mac priority. GitHub does not offer compare-and-set for variables.
  const latest = await api(path + SIGNAL);
  if (latest.value !== signal.value || latest.updated_at !== signal.updated_at ||
      !handoff(latest, name, cfg, now)) return "skipped";
  await api(path + LABEL, "PATCH", { name: "MINIRUNNER", value: next });
  return "updated";
}

export async function reconcile(api, cfg, now, checkBlacksmith) {
  const result = { offline: 0, updated: 0, unchanged: 0, skipped: 0, errors: 0 };
  const names = cfg.repos.map(repo => cfg.owner + "/" + repo);
  const candidates = [];
  let complete = true;
  for (const name of names) {
    try {
      const { unverified, candidate } = await observe(api, name, cfg, now);
      if (unverified) complete = false;
      if (candidate) candidates.push(candidate);
    } catch {
      // Missing heartbeat, inaccessible repository or missing label.
      // Never initialize a repository on the Worker's authority alone.
      complete = false;
      result.errors++;
    }
  }
  result.offline = candidates.length;
  if (!candidates.length) return result;

  let github = false;
  let blacksmith = false;
  if (complete) {
    try {
      const busy = await occupied(api, names);
      if (!busy.has(GITHUB) && candidates.some(c => c.mac.github)) {
        github = await githubReady(api, cfg.owner, now).catch(() => { result.errors++; return false; });
      }
      if (!busy.has(BLACKSMITH) && candidates.some(c => c.mac.blacksmith && !(github && c.mac.github))) {
        blacksmith = await checkBlacksmith().catch(() => { result.errors++; return false; });
      }
    } catch {
      // A partial queue never counts as free capacity.
      result.errors++;
    }
  }
  for (const item of candidates) {
    const next = github && item.mac.github ? GITHUB :
      blacksmith && item.mac.blacksmith ? BLACKSMITH : LOCAL;
    try {
      result[await publish(api, cfg, item, next, now)]++;
    } catch { result.errors++; }
  }
  return result;
}

export async function run(env, request = fetch, now = new Date(), sign) {
  const cfg = settings(env);
  const api = await installationClient(cfg, env.MR_APP_PRIVATE_KEY, request, sign);
  return reconcile(api, cfg, now, () => blacksmithReady(request, env.BLACKSMITH_API_TOKEN, cfg.owner));
}

// Cron only. No public URL, webhook, OAuth callback, billing data or tokens in logs.
export default {
  async scheduled(_event, env) {
    if (!env.MR_APP_PRIVATE_KEY) {
      console.warn("MiniRunner standby inactive. Configure the Worker secret.");
      return;
    }
    try {
      const result = await run(env);
      console.log("MiniRunner standby", result);
    } catch {
      throw new Error("Standby failed. Check the Worker bindings and GitHub installation.");
    }
  },
};
