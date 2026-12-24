import { createAppAuth } from "@octokit/auth-app";

export const LOCAL = "self-hosted";
export const GITHUB = "ubuntu-latest";
export const BLACKSMITH = "blacksmith-2vcpu-ubuntu-2404";
export const LABELS = [LOCAL, GITHUB, BLACKSMITH];
const GH = "https://api.github.com";
const permissions = {
  actions: "read",
  variables: "write",
  organization_administration: "read",
};
const positive = n => Number.isSafeInteger(n) && n > 0;

// A single installation and a small explicit allowlist keep a cron invocation
// within the Free plan's 50 subrequests, even if every label changes.
export function settings(env) {
  const owner = (env.MR_OWNER || "").toLowerCase();
  const repos = (env.MR_REPOSITORIES || "").split(",").map(s => s.trim().toLowerCase());
  const app = Number(env.MR_APP_ID);
  const installation = Number(env.MR_INSTALLATION_ID);
  if (!/^[a-z0-9][a-z0-9-]{0,38}$/.test(owner) || owner.endsWith("-") ||
      !positive(app) || !positive(installation) ||
      repos.length > 3 || new Set(repos).size !== repos.length ||
      repos.some(r => !/^[a-z0-9_.-]{1,100}$/.test(r) || r.includes("..") || r === ".")) {
    throw new Error("Invalid standby configuration");
  }
  return { owner, repos, app, installation };
}

function client(request, bearer) {
  return async (path, method = "GET", body) => {
    const res = await request(GH + path, {
      method, redirect: "manual", signal: AbortSignal.timeout(6000),
      headers: {
        "User-Agent": "MiniRunner-Standby",
        Accept: "application/vnd.github+json",
        "Content-Type": "application/json",
        "X-GitHub-Api-Version": "2022-11-28",
        Authorization: "Bearer " + bearer,
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!res.ok) throw new Error("GitHub request failed");
    if (method === "PATCH" || res.status === 204) return null;
    return res.json();
  };
}

// Use Octokit for App signing. The Worker never uses or receives a Mac user
// token. Its short-lived token cannot administer or register runners.
export async function installationClient(cfg, pem, request, sign = createAppAuth) {
  if (typeof pem !== "string" || !pem.trim()) throw new Error("Missing Worker secret");
  const auth = sign({ appId: cfg.app, privateKey: pem.replaceAll("\\n", "\n") });
  const { token } = await auth({ type: "app" });
  const app = client(request, token);
  const path = "/app/installations/" + cfg.installation;
  const installation = await app(path);
  if (installation.id !== cfg.installation || installation.app_id !== cfg.app ||
      installation.suspended_at !== null || installation.repository_selection !== "selected" ||
      installation.account?.type !== "Organization" ||
      installation.account.login?.toLowerCase() !== cfg.owner) {
    throw new Error("Installation mismatch");
  }
  const grant = await app(path + "/access_tokens", "POST", { repositories: cfg.repos, permissions });
  const allowed = { ...permissions, metadata: "read" };
  if (typeof grant.token !== "string" || !grant.token ||
      Object.entries(permissions).some(([k, v]) => grant.permissions?.[k] !== v) ||
      Object.entries(grant.permissions).some(([k, v]) => allowed[k] !== v)) {
    throw new Error("Unrecognized installation grant");
  }
  return client(request, grant.token);
}

export function privateRepo(repo, name) {
  return repo?.private === true && repo.visibility === "private" &&
    repo.archived === false && repo.disabled === false &&
    repo.full_name?.toLowerCase() === name && repo.owner?.type === "Organization";
}

export function zeroBudget(data) {
  return Array.isArray(data?.budgets) && data.budgets.some(b =>
    b?.budget_scope === "organization" && b.budget_type === "ProductPricing" &&
    Array.isArray(b.budget_product_skus) && b.budget_product_skus.includes("actions") &&
    b.budget_amount === 0 && b.prevent_further_usage === true);
}

export function freeCredit(data) {
  if (!Array.isArray(data?.usageItems)) return false;
  let gross = 0;
  for (const row of data.usageItems) {
    if (typeof row?.product !== "string" || !row.product.trim()) return false;
    if (!/action|sandbox/i.test(row.product + " " + (row.sku ?? ""))) continue;
    if (row.netAmount !== 0 || !Number.isFinite(row.grossAmount) || row.grossAmount < 0) return false;
    gross += row.grossAmount;
  }
  // Same conservative allowance and six-hour reserve as free_pool.rs.
  return Math.ceil(gross * 1000) <= 12_000 - 361 * 6;
}

export async function githubReady(api, owner, now) {
  const base = "/organizations/" + owner + "/settings/billing";
  if (!zeroBudget(await api(base + "/budgets?scope=organization&per_page=100"))) return false;
  const period = `year=${now.getUTCFullYear()}&month=${now.getUTCMonth() + 1}`;
  return freeCredit(await api(base + "/usage/summary?" + period));
}

function completePage(data, key) {
  if (!Array.isArray(data?.[key]) || data.total_count !== data[key].length) {
    throw new Error("Incomplete Actions scan");
  }
  return data[key];
}

// One active or queued job occupies a provider across the entire pool.
// Never infer a free slot from truncated results.
export async function occupied(api, privateNames) {
  const busy = new Set();
  const runs = new Set();
  for (const name of privateNames) {
    const base = "/repos/" + name + "/actions/runs";
    for (const status of ["queued", "in_progress"]) {
      const data = await api(base + "?status=" + status + "&per_page=10");
      for (const run of completePage(data, "workflow_runs")) {
        if (!positive(run?.id)) throw new Error("Invalid run");
        runs.add(base + "/" + run.id + "/jobs?per_page=100");
        if (runs.size > 8) throw new Error("Busy pool");
      }
    }
  }
  for (const url of runs) {
    const data = await api(url);
    for (const job of completePage(data, "jobs")) {
      if (job?.status === "completed" || job?.status === "skipped") continue;
      if (!Array.isArray(job?.labels) || !job.labels.length ||
          job.labels.some(label => typeof label !== "string" || !label)) {
        throw new Error("Unknown job labels");
      }
      for (const label of job.labels) {
        if (/^blacksmith-/i.test(label)) busy.add(BLACKSMITH);
        if (/^(ubuntu|windows|macos)-/i.test(label)) busy.add(GITHUB);
      }
    }
  }
  return busy;
}
