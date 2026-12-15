// Full browser test. Real Keycloak, callback, database and vault; no mocked API.
import https from 'node:https';
import http from 'node:http';
import fs from 'node:fs';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {randomBytes} from 'node:crypto';
const {chromium}=createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE);
const origin='https://localhost:18443';
const endpoint='/account/portal/integrations/clockify/credential';
const server=https.createServer({key:fs.readFileSync(process.env.E2E_TLS_KEY),cert:fs.readFileSync(process.env.E2E_TLS_CERT)},(req,res)=>{
  const upstream=http.request({hostname:'127.0.0.1',port:18080,path:req.url,method:req.method,
    headers:{...req.headers,host:'localhost:18443','x-forwarded-proto':'https'}},r=>{
    res.writeHead(r.statusCode,r.headers);r.pipe(res);
  });
  upstream.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end();});
  req.pipe(upstream);
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(18443,resolve);});
let browser;
try{
  browser=await chromium.launch({headless:true});
  async function register(){
    const ctx=await browser.newContext({ignoreHTTPSErrors:true});
    const page=await ctx.newPage();
    page.on('response',r=>{
      const u=new URL(r.url());
      if(u.pathname==='/account/callback')console.log('Real callback HTTP status:',r.status());
    });
    const username='ci-'+randomBytes(8).toString('hex');
    await page.goto(origin+'/account');
    await page.getByRole('link',{name:/Sign in or create account/}).click();
    await page.getByRole('link',{name:/register/i}).click();
    await page.locator('input[name="username"]').fill(username);
    // The real theme must generate the one-time password, no SMTP.
    const password=await page.getByLabel('Generated password').inputValue({timeout:15000});
    assert.ok(password.length>=20);
    await page.getByText('I have saved my password.',{exact:false}).click();
    await page.locator('#kc-register-form [type="submit"]').click();
    await page.getByRole('heading',{name:'My integrations'}).waitFor({timeout:30000});
    await page.getByRole('button',{name:/Clockify.*Set up/}).waitFor();
    assert.equal(new URL(page.url()).pathname,'/account');
    console.log('Registered real user and completed OAuth callback.');
    return {ctx,page,username,password};
  }
  async function api(page,method='GET',value){
    return page.evaluate(async({endpoint,method,value})=>{
      const response=await fetch(endpoint,{method,headers:{'X-Portal-Request':'1',...(value?{'Content-Type':'application/json'}:{})},credentials:'same-origin',mode:'same-origin',referrerPolicy:'same-origin',body:value?JSON.stringify({value}):undefined});
      return {status:response.status,body:response.status===200?await response.json():null};
    },{endpoint,method,value});
  }
  const a=await register();
  await a.page.getByRole('button',{name:/Clockify.*Set up/}).click();
  await a.page.getByLabel('API key',{exact:true}).fill('fictional-ci-key-a');
  await a.page.getByRole('button',{name:'Save & continue'}).click();
  await a.page.getByText('Credential saved. Connectivity has not been tested.',{exact:true}).waitFor();
  assert.deepEqual(await api(a.page),{status:200,body:{connected:true}});
  const b=await register();
  assert.deepEqual(await api(b.page),{status:200,body:{connected:false}});
  assert.equal((await api(b.page,'PUT','fictional-ci-key-b')).status,204);
  assert.deepEqual(await api(a.page),{status:200,body:{connected:true}});
  // New browser context ensures a real username/password sign-in, not SSO reuse.
  await a.ctx.close();
  const next=await browser.newContext({ignoreHTTPSErrors:true});
  const page=await next.newPage();
  await page.goto(origin+'/account');
  await page.getByRole('link',{name:/Sign in or create account/}).click();
  await page.locator('input[name="username"]').fill(a.username);
  await page.locator('input[name="password"]').fill(a.password);
  await page.locator('#kc-login').click();
  await page.getByRole('button',{name:/Clockify.*Credential saved/}).waitFor({timeout:30000});
  assert.deepEqual(await api(page),{status:200,body:{connected:true}});
  assert.equal((await api(page,'DELETE')).status,204);
  assert.deepEqual(await api(page),{status:200,body:{connected:false}});
  assert.deepEqual(await api(b.page),{status:200,body:{connected:true}});
  await next.close();await b.ctx.close();
  console.log('Real registration, login, credential persistence, delete and user isolation passed.');
}finally{
  await browser?.close();
  await new Promise(resolve=>server.close(resolve));
}
