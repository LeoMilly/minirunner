import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import worker, { handoff, run } from "../src/index.mjs";
import { BLACKSMITH, GITHUB, LOCAL, freeCredit, settings, zeroBudget } from "../src/github.mjs";
import { blacksmithReady, zeroRunnerLimit } from "../src/blacksmith.mjs";

const now = new Date("2026-05-01T00:12:05Z");
const date = seconds => new Date(now.getTime() - 1000 * seconds).toISOString();
const env = {
  MR_APP_ID: "42", MR_INSTALLATION_ID: "11", MR_REPOSITORIES: "web", MR_OWNER: "Acme",
  MR_APP_PRIVATE_KEY: generateKeyPairSync("rsa", { modulusLength: 2048 })
    .privateKey.export({ type: "pkcs8", format: "pem" }),
  BLACKSMITH_API_TOKEN: "test-blacksmith",
};
const budget = {
  budget_type: "ProductPricing", budget_scope: "organization",
  budget_amount: 0, prevent_further_usage: true, budget_product_skus: ["actions"],
};
const runner = {
  group: "runners", set: true, enforced: true, limit_usd: 0, usage_count: 1,
  usage: [{ member: null, blocked: false, spent_usd: 0 }],
};
const mac = {
  v: 1, state: "online", at: 1777594200, repo: "acme/web", app: 42,
  installation: 11, github: true, blacksmith: true,
};
const response = body => Response.json(body);
function signal(age, options) {
  return { name: "MINIRUNNER_MAC", updated_at: date(age), value: JSON.stringify({ ...mac, ...options }) };
}

function fixture() {
  const f = {
    env: { ...env },
    installation: { id: 11, app_id: 42, suspended_at: null, repository_selection: "selected",
      account: { type: "Organization", login: "ACME" } },
    private: true,
    signal: signal(91),
    label: { name: "MINIRUNNER", value: LOCAL, updated_at: date(91) },
    jobs: [],
    budgets: [{ ...budget }],
    items: [{ product: "Actions", grossAmount: 0.6, netAmount: 0 }],
    spend: { org: "Acme", limits: [structuredClone(runner)] },
    calls: [], writes: [], rpc: [], violations: [],
  };
  function verify(condition, context) {
    if (!condition) f.violations.push(context);
  }
  async function request(url, init) {
    const { pathname: path, origin, searchParams: params } = new URL(url);
    f.calls.push(path);
    verify(init.redirect === "manual", "redirect handling");
    const body = init.body && JSON.parse(init.body);
    if (origin === "https://mcp.blacksmith.sh") {
      verify(path === "/mcp" && init.headers.Authorization === "Bearer test-blacksmith", "Blacksmith token");
      const { id, method } = body;
      f.rpc.push(method);
      const reply = result => ({ jsonrpc: "2.0", id, result });
      if (method === "initialize") return Response.json(reply({ protocolVersion: "2025-06-18" }),
        { headers: { "Mcp-Session-Id": "test-session" } });
      verify(init.headers["Mcp-Session-Id"] === "test-session", "MCP session");
      if (method === "notifications/initialized") return new Response(null, { status: 202 });
      if (method === "tools/list") return response(reply({ tools: f.tools ?? [
        { name: "get_spend_limits", inputSchema: { properties: { group: {} } } },
      ] }));
      verify(method === "tools/call" && body.params.name === "get_spend_limits" &&
        body.params.arguments.group === "runners", "only spend limits");
      return new Response("event: message\r\ndata: " + JSON.stringify(reply({ structuredContent: f.spend })) + "\r\n\r\n",
        { headers: { "content-type": "text/event-stream" } });
    }
    verify(origin === "https://api.github.com", "GitHub origin");
    if (path.startsWith("/app/")) {
      verify(/^Bearer [\w-]+\.[\w-]+\.[\w-]+$/.test(init.headers.Authorization), "Octokit App JWT");
      if (path === "/app/installations/11") return response(f.installation);
      verify(path === "/app/installations/11/access_tokens" && init.method === "POST", "installation token");
      verify(body.repositories.join(",") === f.env.MR_REPOSITORIES, "allowlist");
      verify(!body.permissions.administration && body.permissions.variables === "write" &&
        body.permissions.organization_administration === "read" && body.permissions.actions === "read",
      "scoped Worker grant");
      return response({ token: "ghs_test", permissions: { ...body.permissions, ...f.extra } });
    }
    verify(init.headers.Authorization === "Bearer ghs_test", "short-lived token");
    if (path.includes("/billing/")) {
      if (f.noBilling) return new Response(null, { status: 403 });
      if (path.endsWith("/budgets")) return response({ budgets: f.budgets });
      verify(params.get("year") === "2026" && params.get("month") === "5", "billing month");
      return response({ usageItems: f.items });
    }
    const repo = path.split("/")[3];
    verify(f.env.MR_REPOSITORIES.split(",").includes(repo), "no unrelated repository");
    if (path === "/repos/acme/" + repo) {
      return response({ private: f.private, visibility: "private", archived: false, disabled: false,
        full_name: "acme/" + repo, owner: { type: "Organization" } });
    }
    if (path.endsWith("/MINIRUNNER_MAC")) {
      if (f.missing) return new Response(null, { status: 404 });
      if (f.restarted && f.calls.filter(p => p === path).length > 1) return response(signal(0));
      if (repo !== "web") return response(signal(92, { repo: "acme/" + repo }));
      return response(f.signal);
    }
    if (path.endsWith("/MINIRUNNER")) {
      if (init.method === "PATCH") {
        verify(body.name === "MINIRUNNER", "label name");
        f.writes.push(body.value);
        return new Response(null, { status: 204 });
      }
      if (f.changed && f.calls.filter(p => p === path).length > 1) return response({ ...f.label, value: "other" });
      return response(f.label);
    }
    if (path.endsWith("/runs")) {
      const pending = params.get("status") === "queued" ? f.jobs.map((_, i) => ({ id: i + 1 })) : [];
      return response({ total_count: f.partial ? 11 : pending.length, workflow_runs: pending });
    }
    if (path.endsWith("/jobs")) return response({ total_count: f.jobs.length, jobs: f.jobs });
    f.violations.push("unexpected route");
    throw new Error("unexpected route");
  }
  f.execute = async () => {
    const result = await run(f.env, request, now);
    assert.deepEqual(f.violations, []);
    assert.ok(f.calls.length <= 50);
    return result;
  };
  return f;
}

test("no public HTTP route and no configuration defaults to a live repository", async () => {
  assert.equal(worker.fetch, undefined);
  for (const bad of [{ MR_OWNER: "foo/bar" }, { MR_APP_ID: "0" }, { MR_REPOSITORIES: "../a" },
    { MR_REPOSITORIES: "a,a" }, { MR_REPOSITORIES: "a,b,c,d" }, { MR_INSTALLATION_ID: "" }]) {
    assert.throws(() => settings({ ...env, ...bad }));
  }
  const f = fixture();
  f.installation.account.login = "moved";
  await assert.rejects(f.execute);
  assert.equal(f.calls.length, 1);
  const broad = fixture();
  broad.extra = { administration: "write" };
  await assert.rejects(broad.execute);
  assert.equal(broad.calls.length, 2);
});

test("only a valid, opted-in, stale or explicitly offline signal authorizes handoff", () => {
  const read = v => handoff(v, "acme/web", settings(env), now);
  assert.equal(read(signal(90)), null);
  assert.ok(read(signal(91)));
  assert.ok(read(signal(0, { state: "offline" })));
  for (const change of [{ state: "paused" }, { state: "other" }, { v: 2 }, { installation: 77 },
    { repo: "other/web" }, { app: 81 }, { at: 0 }, { github: false, blacksmith: false }]) {
    assert.equal(read(signal(999, change)), null);
  }
  for (const invalid of [null, signal(-2), { ...signal(100), value: "{}" }, { ...signal(100), updated_at: "" }]) {
    assert.equal(read(invalid), null);
  }
});

test("new jobs switch to GitHub after 90s or on clean shutdown without any router job", async () => {
  for (const marker of [signal(91), signal(0, { state: "offline" })]) {
    const f = fixture();
    f.signal = marker;
    const result = await f.execute();
    assert.equal(result.updated, 1);
    assert.deepEqual(f.writes, [GITHUB]);
    assert.deepEqual(f.rpc, []);
  }
});

test("healthy and paused Macs, foreign labels, missing or private-to-public transitions are left alone", async () => {
  for (const options of [{ signal: signal(39) }, { signal: signal(999, { state: "paused" }) },
    { private: false }, { missing: true }, { label: { name: "MINIRUNNER", value: "paid-label" } }]) {
    const f = Object.assign(fixture(), options);
    await f.execute();
    assert.deepEqual(f.writes, []);
    assert.ok(f.calls.every(p => !p.includes("/billing/")));
  }
});

test("a wake-up or concurrent label edit wins during the final check", async () => {
  for (const key of ["restarted", "changed"]) {
    const f = fixture();
    f[key] = true;
    assert.equal((await f.execute()).skipped, 1);
    assert.deepEqual(f.writes, []);
  }
});

test("GitHub unavailable or busy falls through to independently verified Blacksmith", async () => {
  for (const options of [{ noBilling: true }, { budgets: [] }, { items: [{ product: "Actions", grossAmount: 10, netAmount: 0 }] },
    { jobs: [{ status: "queued", labels: [GITHUB] }] }, { signal: signal(99, { github: false }) }]) {
    const f = Object.assign(fixture(), options);
    await f.execute();
    assert.deepEqual(f.writes, [BLACKSMITH]);
    assert.deepEqual(f.rpc, ["initialize", "notifications/initialized", "tools/list", "tools/call"]);
  }
});

test("an incomplete scan, two occupied providers or uncertain spending restore self-hosted", async () => {
  for (const options of [{ partial: true }, { jobs: [{ labels: [] }] }, { jobs: [{ labels: [GITHUB] }, { labels: [BLACKSMITH] }] },
    { budgets: [], spend: { org: "wrong", limits: [runner] } }, { budgets: [], tools: [{ name: "set_spend_limits" }] },
    { budgets: [], signal: signal(91, { blacksmith: false }) }, { jobs: Array(9).fill({ labels: ["unrelated"] }) }]) {
    const f = Object.assign(fixture(), options);
    f.label.value = GITHUB;
    await f.execute();
    assert.deepEqual(f.writes, [LOCAL]);
  }
  const f = fixture();
  delete f.env.BLACKSMITH_API_TOKEN;
  f.noBilling = true;
  f.label.value = BLACKSMITH;
  await f.execute();
  assert.deepEqual(f.writes, [LOCAL]);
  assert.deepEqual(f.rpc, []);
});

test("no redundant PATCH, scoped configuration and bounded subrequests", async () => {
  const f = fixture();
  f.label.value = GITHUB;
  assert.equal((await f.execute()).unchanged, 1);
  assert.deepEqual(f.writes, []);
  const three = fixture();
  three.env.MR_REPOSITORIES = "web,api,docs";
  three.jobs = [{ labels: [GITHUB] }, { labels: [LOCAL] }];
  await three.execute();
  assert.deepEqual(three.writes, [BLACKSMITH, BLACKSMITH, BLACKSMITH]);
});

test("spending rules reject alerts, paid usage, sandbox spillover and partial data", async () => {
  assert.ok(zeroBudget({ budgets: [budget] }));
  for (const bad of [{ budget_scope: "repository" }, { budget_product_skus: ["actions_linux"] },
    { prevent_further_usage: false }, { budget_amount: 1 }, { budget_type: "SkuPricing" }]) {
    assert.equal(zeroBudget({ budgets: [{ ...budget, ...bad }] }), false);
  }
  const usage = { product: "Actions", grossAmount: 9.834, netAmount: 0 };
  assert.ok(freeCredit({ usageItems: [usage] }));
  assert.equal(freeCredit({ usageItems: [usage, { product: "Cloud Sandbox", grossAmount: 0.001, netAmount: 0 }] }), false);
  for (const bad of [{ product: "" }, { netAmount: 0.01 }, { grossAmount: null }, { grossAmount: -5 }]) {
    assert.equal(freeCredit({ usageItems: [{ ...usage, ...bad }] }), false);
  }
  const spend = limit => zeroRunnerLimit({ org: "acme", limits: [limit] }, "acme");
  assert.ok(spend(runner));
  for (const bad of [{ enforced: false }, { set: false }, { limit_usd: 1 }, { usage_count: 2 },
    { usage: [{ member: null, blocked: true, spent_usd: 0 }] }, { usage: [] }]) {
    assert.equal(spend({ ...runner, ...bad }), false);
  }
  assert.equal(await blacksmithReady(() => assert.fail(), "", "acme"), false);
});
