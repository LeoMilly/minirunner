// Optional. Use only the documented Blacksmith MCP origin with the
// operator's separate CLI token. Never execute arbitrary advertised tools.
const endpoint = "https://mcp.blacksmith.sh/mcp";
const protocol = "2025-06-18";
const reads = new Set(["get_spend_limits", "list_spend_limits", "spend_limits", "get_usage_limits", "usage_limits"]);

export function zeroRunnerLimit(data, owner) {
  if (data?.org?.toLowerCase() !== owner || !Array.isArray(data.limits)) return false;
  const runners = data.limits.filter(l => l?.group === "runners");
  if (runners.length !== 1) return false;
  const [limit] = runners;
  if (limit.set !== true || limit.enforced !== true || limit.limit_usd !== 0 ||
      limit.usage_count !== 1 || !Array.isArray(limit.usage) || limit.usage.length !== 1) return false;
  const [row] = limit.usage;
  return row?.member === null && row.blocked === false && row.spent_usd === 0 &&
    (row.limit_usd == null || row.limit_usd === 0);
}

function result(body, type, id) {
  if (body.length > 256 * 1024) throw new Error("Unexpected MCP response");
  const events = type.startsWith("text/event-stream")
    ? body.split(/\r?\n\r?\n/).map(block => block.split(/\r?\n/)
        .filter(line => line.startsWith("data:")).map(line => line.slice(5)).join("\n"))
    : [body];
  for (const event of events) {
    if (!event.trim()) continue;
    const reply = JSON.parse(event);
    if (reply?.jsonrpc !== "2.0" || reply.id !== id) continue;
    if (reply.error || !reply.result || reply.result.isError) break;
    return reply.result;
  }
  throw new Error("Missing MCP result");
}

function payload(response) {
  if (response.structuredContent) return response.structuredContent;
  const items = response.content;
  if (items?.length !== 1 || items[0]?.type !== "text") throw new Error("Missing spend data");
  // Only complete JSON is accepted. No parsing prose or log excerpts.
  return JSON.parse(items[0].text);
}

export async function blacksmithReady(request, token, owner) {
  if (typeof token !== "string" || !token) return false;
  const headers = {
    Accept: "application/json, text/event-stream",
    "Content-Type": "application/json",
    Authorization: "Bearer " + token,
  };
  let serial = 0;
  async function rpc(method, params, notification = false) {
    const id = notification ? undefined : ++serial;
    const res = await request(endpoint, {
      method: "POST", headers: { ...headers }, redirect: "manual", signal: AbortSignal.timeout(5000),
      body: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
    });
    if (!res.ok) throw new Error("Blacksmith request failed");
    const session = res.headers.get("mcp-session-id");
    if (method === "initialize" && session) headers["Mcp-Session-Id"] = session;
    if (notification) return;
    return result(await res.text(), res.headers.get("content-type") || "", id);
  }
  const hello = await rpc("initialize", {
    protocolVersion: protocol, capabilities: {},
    clientInfo: { name: "MiniRunner-Standby", version: "1.0" },
  });
  if (hello.protocolVersion !== protocol) return false;
  headers["MCP-Protocol-Version"] = protocol;
  await rpc("notifications/initialized", {}, true);
  const tools = (await rpc("tools/list", {})).tools;
  if (!Array.isArray(tools)) return false;
  const tool = tools.find(t => reads.has(t?.name) && t.annotations?.readOnlyHint !== false);
  if (!tool) return false;
  const props = tool.inputSchema?.properties || {};
  const args = {};
  if (props.group) args.group = "runners";
  if (props.org) args.org = owner;
  const call = (name, args) => rpc("tools/call", { name, arguments: args });
  const data = payload(await call(tool.name, args));
  if (!data || !Array.isArray(data.limits)) return false;
  if (data.org === undefined && tools.some(t => t?.name === "whoami")) {
    const identity = payload(await call("whoami", {}));
    return zeroRunnerLimit({ ...data, org: identity.org }, owner);
  }
  return zeroRunnerLimit(data, owner);
}
