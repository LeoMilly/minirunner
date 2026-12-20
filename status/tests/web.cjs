// Exercise the exact dashboard script. No server, real timer or network.
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')
const html = fs.readFileSync(__dirname+'/../index.html','utf8')
const script = html.split('<script>')[1].split('</script>')[0]
const element = () => ({children:[], append(...items){this.children.push(...items)}, replaceChildren(){this.children=[]}})
const fields = {}
let now = 1000000, response, checks = 0
const env = vm.createContext({
  document: {getElementById: id => fields[id] ??= element(), createElement: element, addEventListener(){}},
  Date: class extends Date { static now(){return now} }, setInterval(){}, AbortSignal,
  navigator: {onLine:true},
  fetch: async path => {
    assert.equal(path,'/status')
    if(response instanceof Error) throw response
    return response
  }
})
const host = {version:1,checked:1000,load:1.8,disk:40,cores:8}
const sample = {...host,sample:970,state:'monitoring',busy:1,idle:0,capacity:2,maximum:3,free:1,cpu:25,memory:63}
const ok = data => ({ok:true,status:200,json:async()=>data})
function expect(label, mac, state, hostCount, jobCount) {
  assert.deepEqual([fields.mac.textContent,fields.state.textContent,fields.host.children.length,fields.jobs.children.length],
    [mac,state,hostCount,jobCount],label)
  checks++
}
function at(seconds) {
  now = seconds*1000
  vm.runInContext('render()',env)
}
async function refresh(next) {
  response = next
  await fields.refresh.onclick()
}
async function test(){
  response=ok(sample)
  await vm.runInContext(script,env)
  expect('initial','Responded','Monitoring',3,6)
  await refresh(ok({...sample,queueSample:950,localQueued:3,github:{running:1,queued:0},blacksmith:{running:0,queued:1}}))
  assert.equal(fields.hosted.children.length,5)
  assert.equal(fields.providers.hidden,false)
  checks++
  at(1011)
  assert.equal(fields.hosted.children.length,0)
  assert.equal(fields.providers.hidden,true)
  checks++
  at(1089)
  expect('89s Mac, 119s runner','Responded','Monitoring',3,6)
  at(1090)
  expect('90s Mac cutoff','Stale','Unknown',0,0)
  at(1091)
  expect('original 91s Mac, 121s runner','Stale','Unknown',0,0)
  now=1000000
  await refresh(ok({...sample,sample:950}))
  at(1070)
  expect('70s Mac, 120s runner','Responded','Monitoring',3,6)
  at(1071)
  expect('71s Mac, 121s runner','Responded','Stale',3,0)
  now=1000000
  await refresh(ok({...host,state:'unknown'}))
  expect('no snapshot','Responded','Unknown',3,0)
  await refresh(ok({...host,sample:800,state:'stale'}))
  expect('server reports stale sample','Responded','Stale',3,0)
  await refresh(ok({...sample,state:undefined}))
  expect('malformed runner','Responded','Unknown',3,0)
  await refresh(ok({...sample,sample:1001}))
  expect('future sample','Responded','Unknown',3,0)
  await refresh(ok(sample))
  env.navigator.onLine=false
  await refresh(new Error('offline'))
  expect('client offline','Offline','Unknown',0,0)
  assert.match(fields.seen.textContent,/Last response/)
  env.navigator.onLine=true
  await refresh(new Error('timeout'))
  expect('host unreachable','Unreachable','Unknown',0,0)
  await refresh(ok(sample))
  await refresh({ok:false,status:403})
  expect('authorization revoked','Access denied','Unknown',0,0)
  assert.doesNotMatch(fields.seen.textContent,/Last response/)
  await refresh({ok:false,status:401})
  expect('missing authorization','Access denied','Unknown',0,0)
  await refresh(ok({...sample,state:'paused'}))
  expect('recovery','Responded','Paused',3,6)
  const ko=vm.createContext({
    document:{...env.document,documentElement:{}},navigator:{language:'ko-KR',onLine:true},
    Date:env.Date,setInterval(){},AbortSignal,fetch:env.fetch
  })
  response=ok(sample)
  await vm.runInContext(script,ko)
  expect('Korean reading','응답 확인','모니터링 중',3,6)
  assert.equal(fields.refresh.textContent,'새로고침')
  assert.equal(fields.jobs.children[0].children[0].textContent,'실행 중')
  await refresh(ok({...host,state:'unknown'}))
  expect('Korean before onboarding','응답 확인','알 수 없음',3,0)
  console.log(checks+' dashboard checks passed')
}
test().catch(e=>{console.error(e);process.exitCode=1})
