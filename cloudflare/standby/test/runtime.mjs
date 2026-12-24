// Execute the Wrangler bundle in workerd. All outbound traffic ends at this
// in-memory fake, including the scoped token exchange. No Cloudflare login.
import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { Miniflare, Response, convertV4MiniflareOptions } from "miniflare";

const config = JSON.parse(readFileSync("wrangler.jsonc", "utf8"));
const bindings = {
  MR_OWNER: "acme", MR_APP_ID: "42", MR_INSTALLATION_ID: "11", MR_REPOSITORIES: "web",
  MR_APP_PRIVATE_KEY: generateKeyPairSync("rsa", { modulusLength: 2048 })
    .privateKey.export({ type: "pkcs8", format: "pem" }),
};
const last = new Date(Date.now() - 120_000).toISOString();
const writes = [];
let redirect = false;
let violation = false;

async function github(req) {
  const url = new URL(req.url);
  const path = url.pathname;
  assert.equal(url.origin, "https://api.github.com");
  if (path.startsWith("/app/")) {
    assert.match(req.headers.get("Authorization"), /^Bearer [\w-]+\.[\w-]+\.[\w-]+$/);
  } else {
    assert.equal(req.headers.get("Authorization"), "Bearer fixture");
  }
  if (path === "/app/installations/11") {
    if (redirect) return Response.redirect("https://other.invalid/", 302);
    return Response.json({
      id: 11, app_id: 42, suspended_at: null, repository_selection: "selected",
      account: { type: "Organization", login: "acme" },
    });
  }
  if (path.endsWith("/access_tokens")) {
    return Response.json({ token: "fixture", permissions: (await req.json()).permissions });
  }
  if (path.endsWith("/web")) {
    return Response.json({
      private: true, visibility: "private", disabled: false, archived: false,
      full_name: "acme/web", owner: { type: "Organization" },
    });
  }
  if (path.endsWith("/MINIRUNNER_MAC")) {
    return Response.json({
      name: "MINIRUNNER_MAC", updated_at: last,
      value: JSON.stringify({
        v: 1, state: "online", at: Math.floor(Date.parse(last) / 1000), app: 42, installation: 11,
        github: true, blacksmith: true, repo: "acme/web",
      }),
    });
  }
  if (path.endsWith("/MINIRUNNER") && req.method === "PATCH") {
    writes.push(await req.json());
    return new Response(null, { status: 204 });
  }
  if (path.endsWith("/MINIRUNNER")) return Response.json({ name: "MINIRUNNER", value: "self-hosted" });
  if (path.endsWith("/runs")) return Response.json({ total_count: 0, workflow_runs: [] });
  if (path.endsWith("/budgets")) {
    return Response.json({ budgets: [{
      budget_type: "ProductPricing", budget_scope: "organization", budget_amount: 0,
      prevent_further_usage: true, budget_product_skus: ["actions"],
    }] });
  }
  if (path.endsWith("/summary")) return Response.json({ usageItems: [] });
  throw new Error("Unexpected request");
}

const mf = new Miniflare(convertV4MiniflareOptions({
  modules: true, scriptPath: resolve("dist/index.js"), modulesRoot: resolve("dist"),
  compatibilityDate: config.compatibility_date, compatibilityFlags: config.compatibility_flags,
  bindings, outboundService: async req => {
    try { return await github(req); }
    catch { violation = true; return new Response(null, { status: 400 }); }
  },
}));
try {
  const worker = await mf.getWorker();
  const tick = () => worker.scheduled({ scheduledTime: Date.now(), cron: config.triggers.crons[0] });
  assert.equal((await tick()).outcome, "ok");
  assert.deepEqual(writes, [{ name: "MINIRUNNER", value: "ubuntu-latest" }]);
  redirect = true;
  assert.equal((await tick()).outcome, "exception");
  assert.equal(writes.length, 1);
  assert.equal(violation, false);
  console.log("workerd passed · offline handoff and redirect protection");
} finally {
  await mf.dispose();
}
