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
  // Report only named stages and numeric status codes. Query strings, DOM text,
  // user input, cookies, tokens, and API keys must never be written to CI logs.
  function observeAccountFlow(page) {
    const seen = [];
    const stage = path => {
      if (path === '/account/callback') return 'portal callback';
      if (path === '/account') return 'account page';
      if (/\/login-actions\/registration$/.test(path)) return 'registration form';
      if (/\/login-actions\/authenticate$/.test(path)) return 'sign-in form';
      if (/\/login-actions\/required-action$/.test(path)) return 'identity required action';
      if (/\/protocol\/openid-connect\/auth$/.test(path)) return 'identity authorization';
      return 'other page';
    };
    page.on('response', r => {
      if (r.request().isNavigationRequest()) {
        seen.push(stage(new URL(r.url()).pathname) + ' ' + r.request().method() + ' HTTP ' + r.status());
        if (seen.length > 12) seen.shift();
      }
    });
    return async function waitForPortal(label) {
      try {
        await page.getByRole('heading', {name:'My integrations'}).waitFor({timeout:30000});
        if (new URL(page.url()).pathname !== '/account') throw new Error();
      } catch {
        const registration = await page.locator('#kc-register-form').isVisible().catch(() => false);
        const login = await page.locator('#kc-login').isVisible().catch(() => false);
        const alert = await page.getByRole('alert').first().isVisible().catch(() => false);
        const invalid = await page.evaluate(() => {
          const known = ['username', 'email', 'firstName', 'lastName', 'password', 'password-confirm'];
          return known.flatMap(name => {
            const field = document.querySelector('input[name="' + name + '"]');
            const err = document.querySelector('#input-error-' + name);
            const msg = err?.textContent?.trim().toLowerCase() || '';
            if (!msg && field?.getAttribute('aria-invalid') !== 'true' && field?.validity.valid !== false) return [];
            const kind = /missing|required|specify/.test(msg) || field?.validity.valueMissing ? 'required'
              : /match|confirm/.test(msg) ? 'mismatch'
              : /character|digit|letter|password policy/.test(msg) ? 'policy'
              : 'rejected';
            return [name + ':' + kind];
          });
        }).catch(() => []);
        throw new Error(label + ' did not reach the integrations dashboard; page='
          + stage(new URL(page.url()).pathname) + '; registration=' + registration
          + '; login=' + login + '; alert=' + alert + '; invalid=' + invalid.join(',') + '; navigation=' + seen.join(', '));
      }
    };
  }
  async function register(){
    const ctx=await browser.newContext({ignoreHTTPSErrors:true});
    const page=await ctx.newPage();
    const waitForPortal=observeAccountFlow(page);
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
    await waitForPortal('New account registration');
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
  const waitForExistingAccount=observeAccountFlow(page);
  await page.goto(origin+'/account');
  await page.getByRole('link',{name:/Sign in or create account/}).click();
  await page.locator('input[name="username"]').fill(a.username);
  await page.locator('input[name="password"]').fill(a.password);
  await page.locator('#kc-login').click();
  await waitForExistingAccount('Existing account sign-in');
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
