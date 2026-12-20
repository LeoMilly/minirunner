// Execute the exact github-script body with an isolated clock and in-memory APIs.
const assert = require('node:assert/strict')
const AsyncFunction = (async () => {}).constructor
const script = require('node:fs').readFileSync(0, 'utf8')
const route = new AsyncFunction('core','context','fetch','process','Date','setTimeout',script)
const mac = 'minirunner-linux', gh = 'ubuntu-latest', bs = 'blacksmith-2vcpu-ubuntu-2404'
const start = Date.parse('2026-12-10T00:00:00Z')
const base = {mac_label:mac, updated_at:start/1000, offline:true, free_slots:0,
  github_enabled:true, overflow_label:gh, offline_timeout_sec:300}
const ledger = () => ({version:1, month:'2026-12', github:0, external:0, holds:[]})
let cases = 0
async function run(db, opt = {}) {
  let clock = start
  class Clock extends Date {
    constructor(t = clock) { super(t) }
    static now() { return clock }
  }
  const state = {...base,...opt.state}
  const repo = {name:opt.repo || 'web',owner:{type:opt.org?'Organization':'User',login:'tester'}}
  const env = {MAC_LABEL:mac, JOB_COUNT:String(opt.count ?? 1), STATE:opt.raw ?? JSON.stringify(state),
    OFFLINE:opt.off ? 'false':'true', OFFLINE_PAID:opt.paidOffline?'true':'false',
    BILLING_TOKEN:opt.noBilling?'':'read', LEDGER_TOKEN:opt.noLedger?'':'write'}
  const out = {}, calls = []
  const response = (data,status=200) => ({ok:status===200,status,json:async()=>data})
  const fetch = async (url,opts) => {
    calls.push(url)
    if (url.includes('/actions/variables/')) {
      if (opt.readFailure) throw Error()
      if (opt.next) clock+=1000
      return response({value:JSON.stringify({...state,...opt.next})})
    }
    if (url.includes('/billing/')) {
      return response({usageItems:[{product:'Actions',grossAmount:opt.gross===undefined?11.612:opt.gross,
        netAmount:opt.net ?? 0}, ...(opt.extra || [])]},opt.failure?403:200)
    }
    assert.equal(url,'https://api.github.com/repos/tester/minirunner-ledger/contents/reservations.json')
    assert.equal(opts.headers.Authorization,'Bearer write')
    const current = Buffer.from(JSON.stringify(db)).toString('base64')
    if (!opts.method) return response({encoding:'base64',content:current,sha:current},opt.missing?404:200)
    const change = JSON.parse(opts.body)
    if (opt.conflict || change.sha !== current) return response({},409)
    if (opt.denied) return response({},403)
    Object.assign(db,JSON.parse(Buffer.from(change.content,'base64')))
    if (opt.disconnect) throw Error('response lost after write')
    return response({})
  }
  await route({setOutput:(k,v)=>out[k]=v,warning:()=>{}},{payload:{repository:repo}},fetch,
    {env},Clock,(fn,ms)=>{clock+=ms;fn()})
  const jobs = JSON.parse(out.matrix).include
  assert.equal(jobs.length,Number(env.JOB_COUNT))
  assert.equal(out.runner,jobs[0].runner)
  jobs.forEach((job,i)=>assert.equal(job.shard,i))
  return {labels:jobs.map(j=>j.runner),calls,elapsed:clock-start}
}
async function check(expected,opt,db=ledger()) {
  const result = await run(db,{...opt,count:expected.length})
  assert.deepEqual(result.labels,expected,JSON.stringify(opt))
  cases++
  return result
}
async function main() {
  const full = {offline:false,free_slots:0}
  const idle = {offline:false,free_slots:2}
  const proof = {updated_at:start/1000+1}
  await check([gh],{})
  await check([gh,gh,gh,mac],{gross:11.2,org:true})
  for (const opt of [{gross:11.613},{gross:11.8},{gross:null},{gross:-1},{net:1},{failure:true},
    {noBilling:true},{noLedger:true},{missing:true},{denied:true},{conflict:true},{raw:'broken'},
    {state:{github_enabled:false}},{state:{overflow_label:'untrusted'}},{off:true},
    {state:{updated_at:start/1000+1}},{state:{free_slots:-1}},{state:idle,readFailure:true}])
    await check([mac],opt)
  await check([mac],{}, {...ledger(),github:-1})
  await check([mac],{}, {...ledger(),month:'2027-01'})
  await check([gh],{}, {...ledger(),month:'2026-11',github:63})
  await check([gh],{state:{...idle,updated_at:1}})
  assert.equal((await check([gh],{state:full})).elapsed,0)
  const lost = await check([gh],{state:idle})
  assert.equal(lost.elapsed,24000)
  await check([gh],{state:idle,next:{...proof,offline:true}})
  await check([gh],{state:idle,next:{...proof,free_slots:0}})
  await check([mac,mac,gh,gh,gh,bs],{org:true,state:{...idle,blacksmith_budget_usd:1},next:proof,gross:11.2})
  await check([mac,gh,bs,mac],{org:true,state:{...idle,free_slots:1,blacksmith_budget_usd:1},next:proof},
    {...ledger(),external:7})
  const paid = {...full,blacksmith_budget_usd:1}
  const cap = {sampled_at:start/1000,github:1,blacksmith:1,retry_seconds:0,blacksmith_offline:false}
  const limited = {org:true,gross:0,state:{...paid,capacity:cap}}
  await check([mac,mac,gh,bs,mac],{...limited,state:{...limited.state,...idle},next:proof})
  for (const sampled_at of [null,undefined,start/1000-61,start/1000+1,'0']) {
    await check([mac],{...limited,state:{...paid,capacity:{...cap,sampled_at}}})
  }
  const liveDb = ledger()
  const concurrent = await Promise.all(Array.from({length:8},()=>run(liveDb,limited)))
  assert.deepEqual(concurrent.map(r=>r.labels[0]).sort(),[gh,bs,...Array(6).fill(mac)].sort())
  assert.equal(liveDb.github,1)
  assert.equal(liveDb.external,1)
  cases++
  await check([mac],limited,liveDb)
  liveDb.holds.forEach(h=>h.until=start/1000)
  await check([gh,bs,mac],limited,liveDb)
  assert.equal(liveDb.github,2)
  assert.equal(liveDb.external,2)
  const waiting = {...limited,state:{...paid,capacity:{...cap,github:0,blacksmith:0,retry_seconds:6}}}
  const opening = ledger()
  const refreshed = await check([gh],{...waiting,next:{...proof,capacity:cap}},opening)
  assert(refreshed.elapsed>=3000)
  assert.equal(opening.github,1)
  assert.equal(opening.holds.length,1)
  assert.equal((await check([mac],waiting)).elapsed,6000)
  await check([mac],{...waiting,readFailure:true})
  const offline = {...paid,offline:true,capacity:{...cap,github:null,blacksmith:null,blacksmith_offline:true}}
  await check([mac],{org:true,state:offline,gross:12})
  await check([bs],{org:true,state:offline,paidOffline:true,gross:12})
  await check([mac],{org:true,state:offline,paidOffline:true,gross:12,off:true})
  await check([mac],{org:true,state:{...offline,updated_at:start/1000-3601},paidOffline:true,gross:12})
  await check([mac],{...limited,state:{...limited.state,offline:true},paidOffline:true})
  for (const bad of [{github:-1},{blacksmith:1.5},{github:257},{retry_seconds:16},{blacksmith_offline:1}])
    await check([mac],{...limited,state:{...paid,capacity:{...cap,...bad}}})
  await check([mac],{state:paid,gross:12})
  await check([bs],{state:paid,org:true,gross:12})
  await check([bs],{state:{...paid,github_enabled:false},org:true,noBilling:true})
  await check([mac],{state:{...paid,offline:true},org:true,gross:12})
  for (const opt of [{failure:true},{noBilling:true},{gross:null},{net:1},
    {extra:[{product:'cloud sandbox',netAmount:0}]},{extra:[{product:42}]}]) {
    const db = ledger()
    await check([mac],{org:true,state:paid,...opt},db)
    assert.deepEqual(db,ledger())
  }
  await check([mac],{extra:[{product:'cloud sandbox',grossAmount:0.01,netAmount:0}]})
  await check([mac],{extra:[{product:'compute',sku:'Sandbox memory',grossAmount:0.01,netAmount:0}]})
  for (const count of [0,257,1.2]) {
    await assert.rejects(run(ledger(),{count}),/Invalid job count/)
    cases++
  }
  const readOrg = await check([gh],{state:idle,org:true,next:{...proof,free_slots:0,org_variable:true}})
  assert(readOrg.calls.some(url=>url.includes('/organizations/tester/settings/billing/')))
  const orgProbe = await check([mac],{state:{...idle,org_variable:true},org:true,next:proof})
  assert(orgProbe.calls.some(url=>url.includes('/orgs/tester/actions/variables/')))
  await check([gh],{state:{...idle,updated_at:start/1000-31,offline_timeout_sec:30}})
  await check([mac],{state:{...idle,updated_at:start/1000-31,offline_timeout_sec:30},off:true})
  await check([mac],{state:full,gross:11.613})
  const db = ledger()
  const race = await Promise.all(Array.from({length:16},(_,i)=>run(db,{repo:'r'+i,org:true})))
  assert.equal(race.filter(r=>r.labels[0]===gh).length,1)
  assert.equal(db.github,1)
  assert(race.some(r=>r.calls.filter(url=>url.includes('/contents/')).length>=3))
  cases++
  const mixed = ledger()
  const pair = await Promise.all([run(mixed,{state:full}),run(mixed,{repo:'other'})])
  assert.equal(pair.filter(r=>r.labels[0]===gh).length,1)
  cases++
  const failed = ledger()
  await check([mac],{disconnect:true},failed)
  await check([mac],{},failed)
  const holds = ledger()
  await check([mac,mac],{state:idle,next:proof},holds)
  await check([gh],{state:idle,next:proof},holds)
  console.log(cases+' slim routing scenarios passed')
}
main().catch(e=>{console.error(e);process.exitCode=1})
