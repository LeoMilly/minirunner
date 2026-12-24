// Run the production GitHub script with a fixed clock. No GitHub API or token.
const assert = require("node:assert/strict")
const code = require("node:fs").readFileSync(0, "utf8")
const decide = new Function("core", "process", "Date", code)
const now = 1796600000
const state = {version: 1, mac_label: "mini", free_slots: 2, updated_at: now, offline: false}
const gh = "ubuntu-latest"
let passed = 0

function route(change = {}, count = 1, raw) {
  const out = {}
  const env = { MAC_LABEL: "mini", JOB_COUNT: String(count),
    CAPACITY: raw ?? JSON.stringify({...state, ...change}) }
  decide({info() {}, setOutput(key, value) { out[key] = value }}, {env}, {now: () => now * 1000})
  const jobs = JSON.parse(out.matrix).include
  assert.equal(jobs.length, count)
  assert.equal(out.runner, jobs[0].runner)
  assert.ok(out.reason)
  jobs.forEach((job, i) => assert.equal(job.shard, i))
  passed++
  return jobs.map(job => job.runner)
}
function invalid(...args) {
  assert.throws(() => route(...args), /MINIRUNNER_CAPACITY|shards/)
  passed++
}

assert.deepEqual(route(), ["mini"])
assert.deepEqual(route({free_slots: 0}), [gh])
assert.deepEqual(route({offline: true}), [gh])
assert.deepEqual(route({updated_at: now - 90}), ["mini"])
assert.deepEqual(route({updated_at: now - 91}), [gh])
assert.deepEqual(route({}, 5), ["mini", "mini", gh, gh, gh])
assert.deepEqual(route({overflow_label: "untrusted"}, 3), ["mini", "mini", gh])
assert.equal(route({free_slots: 8}, 256).filter(label => label === gh).length, 248)
for (const value of [-1, 1.1, "1", null, 9]) invalid({free_slots: value})
for (const value of [0, now + 6, "2026-01-01", null]) invalid({updated_at: value})
for (const value of ["", "{}", "false", "null", "not-json"]) invalid({}, 1, value)
for (const count of [0, -1, 1.5, 257, "x"]) invalid({}, count)
invalid({version: 2})
invalid({mac_label: "unexpected"})
invalid({offline: "true"})
console.log(passed + " GitHub Auto scenarios passed")
