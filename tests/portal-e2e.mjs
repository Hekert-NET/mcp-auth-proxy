// Full browser test. Real Keycloak, callback, database and vault; no mocked API.
import https from 'node:https';
import http from 'node:http';
import fs from 'node:fs';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {randomBytes, createHash} from 'node:crypto';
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
// Fake mail API: same contract as the real one, keeps messages by recipient.
const mails=[];
const mailServer=http.createServer(async(req,res)=>{
  let body='';for await (const part of req) body+=part;
  if (req.method!=='POST'||req.url!=='/v1/berichten'||req.headers.authorization!=='Bearer '+process.env.MAIL_API_KEY) {res.writeHead(401).end();return;}
  mails.push(JSON.parse(body));res.writeHead(202,{'Content-Type':'application/json'}).end('{}');
});
await new Promise((resolve,reject)=>{mailServer.once('error',reject);mailServer.listen(18090,'0.0.0.0',resolve);});
/** Waits for a message with this subject. Never prints its content: links sign a user in. */
async function mail(to,subject){
  for(const end=Date.now()+20000;Date.now()<end;await new Promise(r=>setTimeout(r,200))){
    const m=mails.find(m=>m.aan[0]===to&&m.onderwerp===subject);
    if(!m)continue;
    assert.equal(m.van,'MCP Gateway <noreply@mcp.example.test>');
    assert.ok(m.sleutel&&m.tekst.includes('Replies are not read.')&&m.html.includes('<h1'));
    // An unrendered template or a Keycloak default must not reach a user.
    assert.ok(!/\$\{|<#|<@|keycloak/i.test(m.tekst+m.html.replaceAll(/href="[^"]*"/g,'')),subject);
    if(process.env.MAIL_OUT)fs.writeFileSync(process.env.MAIL_OUT+'/'+subject.replace(/\W+/g,'-')+'.json',JSON.stringify(m));
    return m;
  }
  throw new Error('No mail "'+subject+'"; received: '+mails.filter(m=>m.aan[0]===to).map(m=>m.onderwerp).join(', '));
}
const linkIn=m=>{
  const link=m.tekst.match(/https:\/\/\S+/)?.[0];
  assert.ok(link?.startsWith(origin+'/auth/realms/mcp/')&&m.html.replaceAll('&amp;','&').includes(link));
  return link;
};
const saved='Your sign-in details are saved';
const newEmail=()=>'ci-'+randomBytes(6).toString('hex')+'@example.test';
/** The generated password, after confirming that it was saved. */
async function generated(page){
  const password=await page.getByLabel('Generated password').inputValue({timeout:15000});
  assert.ok(password.length>=20);
  await page.getByText('I have saved my password.',{exact:false}).click();
  return password;
}
let browser;
try{
  browser=await chromium.launch({headless:true,args:['--host-resolver-rules=MAP chatgpt.com 127.0.0.1']});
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
        await page.getByRole('heading', {name:'My apps'}).waitFor({timeout:30000});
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
    await page.goto(origin+'/account');
    await page.getByRole('link',{name:/Sign in or create account/}).click();
    await page.getByRole('link',{name:/register/i}).click();
    const email=newEmail();
    // The address is the sign-in name: no separate username.
    await page.locator('input[name="email"]').waitFor({timeout:15000});
    assert.equal(await page.locator('input[name="username"]').count(),0);
    await page.locator('input[name="email"]').fill(email);
    // Keycloak asks for the password only after the address is confirmed.
    assert.equal(await page.locator('input[type="password"]').count(),0);
    await page.locator('#kc-register-form [type="submit"]').click();
    const link=linkIn(await mail(email,'Confirm your email address'));
    // The waiting page polls without sending another mail, and continues once the link is opened in another tab.
    await page.locator('#verify-email-waiting').waitFor({timeout:15000});
    await page.waitForEvent('load',{timeout:15000});
    await page.locator('#verify-email-waiting').waitFor({timeout:15000});
    assert.equal(mails.filter(m=>m.aan[0]===email).length,1);
    const tab=await ctx.newPage();
    await tab.goto(link);await tab.close();
    const password=await generated(page);
    await page.locator('#kc-passwd-update-form [type="submit"]').click();
    await waitForPortal('New account registration');
    await page.getByRole('button',{name:/Clockify.*Set up/}).waitFor();
    assert.ok((await mail(email,saved)).tekst.includes(email));
    assert.equal(new URL(page.url()).pathname,'/account');
    console.log('Registered real user and completed OAuth callback.');
    return {ctx,page,password,email};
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
  await a.page.getByText('Your key is saved. We have not checked yet whether it works.',{exact:true}).waitFor();
  assert.deepEqual(await api(a.page),{status:200,body:{connected:true}});
  const b=await register();
  assert.deepEqual(await api(b.page),{status:200,body:{connected:false}});
  assert.equal((await api(b.page,'PUT','fictional-ci-key-b')).status,204);
  assert.deepEqual(await api(a.page),{status:200,body:{connected:true}});
  // New browser context ensures a real address/password sign-in, not SSO reuse.
  await a.ctx.close();
  const next=await browser.newContext({ignoreHTTPSErrors:true});
  const page=await next.newPage();
  const waitForExistingAccount=observeAccountFlow(page);
  await page.goto(origin+'/account');
  await page.getByRole('link',{name:/Sign in or create account/}).click();
  await page.locator('input[name="username"]').fill(a.email);
  await page.locator('input[name="password"]').fill(a.password);
  await page.locator('#kc-login').click();
  await waitForExistingAccount('Existing account sign-in');
  await page.getByRole('button',{name:/Clockify.*Key saved/}).waitFor({timeout:30000});
  assert.deepEqual(await api(page),{status:200,body:{connected:true}});
  assert.equal((await api(page,'DELETE')).status,204);
  assert.deepEqual(await api(page),{status:200,body:{connected:false}});
  assert.deepEqual(await api(b.page),{status:200,body:{connected:true}});

  // Local browser only. The real ChatGPT callback is intercepted and never contacted.
  {
  const consentContext=await browser.newContext({ignoreHTTPSErrors:true,serviceWorkers:'block'});
  const page=await consentContext.newPage();
  const callback='https://chatgpt.com/connector_platform_oauth_redirect';
  const issuer=origin+'/auth/realms/mcp';
  const registration=await page.request.post(origin+'/oauth/register',{data:{
    redirect_uris:[callback], response_types:['code'],
    grant_types:['authorization_code','refresh_token'], token_endpoint_auth_method:'none'
  }});
  assert.equal(registration.status(),201);
  const registered=await registration.json();
  assert.ok(typeof registered.client_id==='string' && !registered.client_secret);
  const verifier=randomBytes(48).toString('base64url');
  const state=randomBytes(24).toString('base64url');
  const auth=new URL(issuer+'/protocol/openid-connect/auth');
  auth.search=new URLSearchParams({response_type:'code',client_id:registered.client_id,redirect_uri:callback,
    // Exactly the scope string ChatGPT sends; Keycloak rejects unassigned scopes.
    scope:'openid offline_access clockify:invoke',resource:origin+'/clockify',state,prompt:'consent',
    code_challenge_method:'S256',code_challenge:createHash('sha256').update(verifier).digest('base64url')});
  let callbackHit;
  const callbackURL=new URL(callback);
  // Observe the callback even if it is a redirect Playwright does not route.
  // Chromium maps the callback host to loopback as defense in depth.
  page.on('request', request=>{
    const incoming=new URL(request.url());
    if (incoming.origin===callbackURL.origin && incoming.pathname===callbackURL.pathname) callbackHit=incoming;
  });
  await page.context().route(url=>url.origin===callbackURL.origin,async route=>{
    const incoming=new URL(route.request().url());
    if (incoming.pathname===callbackURL.pathname) {
      callbackHit=incoming;
      await route.fulfill({status:200,contentType:'text/html',body:'<main id="ci-callback">Local CI callback captured</main>'});
    } else await route.abort();
  });
  let phase='authorization';
  let lastStatus=0;
  let callbackError='none';
  const knownErrors=new Set(['invalid_request','invalid_scope','invalid_target','access_denied','login_required','consent_required','server_error','unauthorized_client','unsupported_response_type']);
  page.on('response', r=>{ if(r.request().isNavigationRequest()) lastStatus=r.status(); });
  try {
    await page.goto(auth.href);
    phase='consent';
    // Keycloak's bundled consent template has an accept control, but no form ID.
    // Do not match the same #kc-login ID on the separate sign-in form.
    const consent=page.locator('form [name="accept"]').first();
    const login=page.locator('form input[name="password"]').first();
    const ready=consent.or(login).or(page.locator('#ci-callback')).first();
    await ready.waitFor({timeout:15000});
    if (callbackHit) {
      const error=callbackHit.searchParams.get('error');
      callbackError=knownErrors.has(error)?error:'unexpected_callback';
      throw new Error();
    }
    if (await login.isVisible()) {
      phase='identity sign-in';
      await page.locator('input[name="username"]').fill(a.email);
      await login.fill(a.password);
      await page.locator('#kc-login').click();
    }
    phase='consent';
    const outgoing=page.waitForRequest(request=>{
      const url=new URL(request.url());
      return url.origin===callbackURL.origin && url.pathname===callbackURL.pathname;
    },{timeout:15000}).catch(()=>null);
    try { await consent.click({timeout:15000}); } catch (error) {
      if (!callbackHit) throw error;
    }
    if (!callbackHit && !(await outgoing)) throw new Error();
    phase='callback';
    if (!callbackHit || callbackHit.searchParams.get('state')!==state ||
        callbackHit.searchParams.get('iss')!==issuer || !callbackHit.searchParams.get('code')) throw new Error();
    phase='token exchange';
    const exchanged=await page.request.post(issuer+'/protocol/openid-connect/token',{form:{
      grant_type:'authorization_code',client_id:registered.client_id,redirect_uri:callback,
      code:callbackHit.searchParams.get('code'),code_verifier:verifier,resource:origin+'/clockify'
    }});
    if (exchanged.status()!==200) throw new Error('HTTP '+exchanged.status());
    const tokens=await exchanged.json();
    if (typeof tokens.access_token!=='string' || typeof tokens.refresh_token!=='string') throw new Error();
    phase='refresh';
    // ChatGPT keeps the connector alive by refreshing the short-lived access token.
    const refreshed=await page.request.post(issuer+'/protocol/openid-connect/token',{form:{
      grant_type:'refresh_token',client_id:registered.client_id,refresh_token:tokens.refresh_token,
      resource:origin+'/clockify'
    }});
    if (refreshed.status()!==200) throw new Error('HTTP '+refreshed.status());
    const renewed=await refreshed.json();
    if (typeof renewed.access_token!=='string') throw new Error();
    const headers={Authorization:'Bearer '+renewed.access_token};
    phase='audience and scope enforcement';
    const clockify=await page.request.get(origin+'/clockify',{headers});
    // This user removed their key above; reaching the credential check proves
    // gateway authorization without sending any data to real Clockify.
    if (clockify.status()!==403 || await clockify.text()!=='Configure your integration credential first') throw new Error();
    const portal=await page.request.get(origin+'/account/integrations/clockify/credential',{headers});
    if (portal.status()!==401) throw new Error('HTTP '+portal.status());
    console.log('Automatic OAuth registration, consent, S256, callback, refresh and resource isolation passed.');
  } catch {
    // Never print Playwright call logs, query strings, tokens, or the verifier.
    const where=new URL(page.url());
    if (callbackHit || where.origin===callbackURL.origin) {
      const query=(callbackHit||where).searchParams;
      const error=query.get('error');
      callbackError=knownErrors.has(error)?error:(query.has('code')?'code_without_observed_consent':(error?'other_oauth_error':'no_code_or_error'));
    }
    const location=where.origin===origin
      ? (where.pathname.includes('/login-actions/')?'identity action':'identity authorization')
      : (where.origin==='https://chatgpt.com'?'intercepted callback':'other');
    const hasAccept=await page.locator('form [name="accept"]').count().catch(()=>0);
    const hasPassword=await page.locator('form input[name="password"]').count().catch(()=>0);
    const hasAlert=await page.locator('[role="alert"],.alert-error').count().catch(()=>0);
    throw new Error('Automatic Clockify browser flow failed at '+phase+'; location='+location+
      '; HTTP='+lastStatus+'; accept='+hasAccept+'; login='+hasPassword+'; alert='+hasAlert+
      '; OAuth='+callbackError);
  }
  }
  // ChatGPT connect wizard: account -> required API key -> consent -> callback.
  // The ChatGPT callback is intercepted locally and never contacted.
  {
  const callback='https://chatgpt.com/connector_platform_oauth_redirect';
  const scope='openid offline_access clockify:invoke';
  const meta=await (await fetch('http://127.0.0.1:18080/.well-known/oauth-authorization-server/auth/realms/mcp')).json();
  assert.equal(meta.authorization_endpoint,origin+'/oauth/authorize');
  const oidc=await (await fetch('http://127.0.0.1:18080/.well-known/openid-configuration/auth/realms/mcp')).json();
  assert.equal(oidc.authorization_endpoint,origin+'/oauth/authorize');
  async function wizardContext(){
    const ctx=await browser.newContext({ignoreHTTPSErrors:true,serviceWorkers:'block'});
    const page=await ctx.newPage();
    const hits=[];const paths=[];
    // Redirects after a form POST may bypass routing and land on Chromium's
    // error page, so the callback is observed on the request itself.
    await ctx.route(url=>url.origin==='https://chatgpt.com',async route=>{
      await route.fulfill({status:200,contentType:'text/html',body:'<main id="ci-callback">Local CI callback captured</main>'});
    });
    page.on('request',r=>{
      const u=new URL(r.url());
      if(r.isNavigationRequest())paths.push(u.pathname);
      if(u.origin==='https://chatgpt.com'&&u.pathname==='/connector_platform_oauth_redirect')hits.push(u);
    });
    async function hit(after,timeout){
      for(const end=Date.now()+timeout;Date.now()<end;await page.waitForTimeout(100))
        if(hits.length>after)return hits.at(-1);
      throw new Error('no callback');
    }
    const reg=await page.request.post(origin+'/oauth/register',{data:{redirect_uris:[callback],response_types:['code'],
      grant_types:['authorization_code','refresh_token'],token_endpoint_auth_method:'none',scope}});
    assert.equal(reg.status(),201);
    const {client_id}=await reg.json();
    function start(){
      const state=randomBytes(16).toString('base64url');const verifier=randomBytes(48).toString('base64url');
      const url=new URL(meta.authorization_endpoint);
      url.search=new URLSearchParams({response_type:'code',client_id,redirect_uri:callback,scope,resource:origin+'/clockify',state,
        code_challenge_method:'S256',code_challenge:createHash('sha256').update(verifier).digest('base64url')});
      return {url:url.href,state,verifier};
    }
    return {ctx,page,hits,paths,client_id,start,hit};
  }
  let phase='setup';
  const w=await wizardContext();
  try{
    phase='account step';
    const first=w.start();
    await w.page.goto(first.url);
    await w.page.getByRole('heading',{name:'Do you have an account?'}).waitFor({timeout:15000});
    phase='new account registration';
    await w.page.getByRole('link',{name:'No, create an account'}).click();
    await w.page.locator('#kc-register-form').waitFor({timeout:15000});
    const email=newEmail();
    await w.page.locator('input[name="email"]').fill(email);
    await w.page.locator('#kc-register-form [type="submit"]').click();
    phase='email confirmation';
    await w.page.goto(linkIn(await mail(email,'Confirm your email address')));
    phase='choose password';
    await generated(w.page);
    await w.page.locator('#kc-passwd-update-form [type="submit"]').first().click();
    phase='api key step';
    await w.page.getByRole('heading',{name:'Add your Clockify API key'}).waitFor({timeout:30000});
    if (w.hits.length) throw new Error();
    await w.page.locator('#wizard-key').fill('fictional-ci-wizard-key');
    await w.page.getByRole('button',{name:'Save & connect →'}).click();
    phase='consent';
    const consent=w.page.locator('form [name="accept"]').first();
    await consent.waitFor({timeout:30000}).catch(()=>{});
    if (!w.hits.length && await consent.isVisible()) await consent.click({noWaitAfter:true});
    phase='callback';
    const hit=await w.hit(0,15000);
    if (hit.searchParams.get('state')!==first.state||!hit.searchParams.get('code')||hit.searchParams.has('error')) throw new Error();
    phase='token exchange';
    const exchanged=await w.page.request.post(meta.token_endpoint,{form:{grant_type:'authorization_code',client_id:w.client_id,
      redirect_uri:callback,code:hit.searchParams.get('code'),code_verifier:first.verifier,resource:origin+'/clockify'}});
    if (exchanged.status()!==200) throw new Error('HTTP '+exchanged.status());
    phase='saved key skips the wizard';
    await w.page.goto(origin+'/account');
    assert.deepEqual(await api(w.page),{status:200,body:{connected:true}});
    const again=w.start();const before=w.paths.length;
    const seen=w.hits.length;
    await w.page.goto(again.url).catch(()=>{});
    const second=await w.hit(seen,30000);
    if (w.paths.slice(before).includes('/account/connect')) throw new Error();
    if (second.searchParams.get('state')!==again.state||!second.searchParams.get('code')) throw new Error();
    phase='connection survives sign-out';
    // The captured callback may still be loading in the first page.
    const own=await w.ctx.newPage();
    await own.goto(origin+'/account');
    await own.getByRole('button',{name:'Sign out'}).click();
    await own.getByRole('link',{name:/Sign in or create account/}).waitFor({timeout:15000});
    const tokens=await exchanged.json();
    const kept=await w.page.request.post(meta.token_endpoint,{form:{grant_type:'refresh_token',client_id:w.client_id,refresh_token:tokens.refresh_token,resource:origin+'/clockify'}});
    if (kept.status()!==200) throw new Error('HTTP '+kept.status());
  } catch (error) {
    // Only the named phase and path; never query strings, tokens or keys.
    throw new Error('Connect wizard failed at '+phase+'; path='+new URL(w.page.url()).pathname+(error.message?'; '+error.message:''));
  }
  await w.ctx.close();
  phase='cancel';
  const c=await wizardContext();
  try{
    const req=c.start();
    await c.page.goto(req.url);
    await c.page.getByRole('heading',{name:'Do you have an account?'}).waitFor({timeout:15000});
    await c.page.getByRole('button',{name:'Cancel connection'}).click({noWaitAfter:true});
    const hit=await c.hit(0,15000);
    if (hit.searchParams.get('error')!=='access_denied'||hit.searchParams.get('state')!==req.state||hit.searchParams.has('code')) throw new Error();
    const invalid=await c.page.request.get(origin+'/oauth/authorize?response_type=code&client_id='+c.client_id+'&redirect_uri='+encodeURIComponent('https://evil.example/cb'),{maxRedirects:0});
    assert.equal(invalid.status(),400);
  } catch (error) {
    throw new Error('Connect wizard failed at '+phase+'; path='+new URL(c.page.url()).pathname+(error.message?'; '+error.message:''));
  }
  await c.ctx.close();
  console.log('Connect wizard: new account, required API key, consent, callback, skip when saved and cancel passed.');
  }
  // Password: change it while signed in, then recover it by mail. Both send a confirmation.
  {
  let phase='change password';
  const confirmations=()=>mails.filter(m=>m.aan[0]===b.email&&m.onderwerp===saved).length;
  // One for the first password, one more for every change.
  const confirmed=async n=>{
    for(const end=Date.now()+10000;confirmations()<n&&Date.now()<end;)await b.page.waitForTimeout(200);
    assert.equal(confirmations(),n);
  };
  try{
    await b.page.goto(origin+'/account');
    await b.page.getByRole('link',{name:'My profile'}).click();
    await b.page.getByRole('link',{name:'Change password'}).click();
    await b.page.locator('#kc-passwd-update-form').waitFor({timeout:15000});
    await generated(b.page);
    await b.page.locator('#kc-passwd-update-form [type="submit"]').first().click();
    await b.page.waitForURL(origin+'/account/profile',{timeout:15000});
    await confirmed(2);
    phase='reset password';
    const ctx=await browser.newContext({ignoreHTTPSErrors:true});
    const page=await ctx.newPage();
    const waitForReset=observeAccountFlow(page);
    await page.goto(origin+'/account/login');
    await page.getByRole('link',{name:/forgot/i}).click();
    await page.locator('input[name="username"]').fill(b.email);
    await page.locator('#kc-reset-password-form [type="submit"]').click();
    await page.goto(linkIn(await mail(b.email,'Reset your password')));
    await page.locator('#kc-passwd-update-form').waitFor({timeout:15000});
    const password=b.password=await generated(page);
    await page.locator('#kc-passwd-update-form [type="submit"]').first().click();
    await waitForReset('Password reset');
    await confirmed(3);
    await ctx.close();
    phase='sign in with the new password';
    const again=await browser.newContext({ignoreHTTPSErrors:true});
    const p=await again.newPage();
    const waitForSignIn=observeAccountFlow(p);
    await p.goto(origin+'/account/login');
    await p.locator('input[name="username"]').fill(b.email);
    await p.locator('input[name="password"]').fill(password);
    await p.locator('#kc-login').click();
    await waitForSignIn('Sign-in with the new password');
    // Both without a portal session and with one, signing in again needs the password.
    for(const lost of [false,true]){
      phase='sign out, portal session lost='+lost;
      // Signed in on screen first: the heading already shows while the session loads.
      await p.getByRole('button',{name:'Sign out'}).waitFor({timeout:15000});
      if(lost)await again.clearCookies({name:'__Host-mcp_session'});
      await p.getByRole('button',{name:'Sign out'}).click();
      await p.getByRole('link',{name:/Sign in or create account/}).click();
      await p.locator('input[name="password"]').waitFor({timeout:15000});
      if(await p.locator('input[name="username"]').isVisible())await p.locator('input[name="username"]').fill(b.email);
      await p.locator('input[name="password"]').fill(password);
      await p.locator('#kc-login').click();
      await waitForSignIn('Sign-in after sign-out');
    }
    await again.close();
  } catch (error) {
    throw new Error('Password flow failed at '+phase+'; '+String(error.message).split('\n')[0]);
  }
  // Profile: the name changes at once, the address only after the new one is confirmed.
  phase='profile';
  try{
    const page=b.page;
    const field=name=>page.locator('.row',{hasText:name});
    const heading=page.getByRole('heading',{name:'My profile'});
    await page.goto(origin+'/account/login?to=profile');
    await heading.or(page.locator('#kc-login')).first().waitFor({timeout:15000});
    // The password reset ended this session.
    if(await page.locator('#kc-login').isVisible()){
      await page.locator('input[name="username"]').fill(b.email);
      await page.locator('input[name="password"]').fill(b.password);
      await page.locator('#kc-login').click();
    }
    await heading.waitFor({timeout:15000});
    await field('Email address').getByText(/^Confirmed/).waitFor();
    phase='profile name';
    await page.getByRole('link',{name:'Change name'}).click();
    await page.locator('input[name="firstName"]').waitFor({timeout:15000});
    assert.equal(await page.locator('input[name="email"]:not([readonly]):not([disabled])').count(),0);
    await page.locator('input[name="firstName"]').fill('Ci');
    await page.locator('input[name="lastName"]').fill('Tester');
    await page.locator('form [type="submit"]').first().click();
    await field('Name').getByText('Ci Tester').waitFor({timeout:15000});
    phase='profile address';
    const fresh=newEmail();
    await page.getByRole('link',{name:'Change email address'}).click();
    await page.locator('input[name="email"]').fill(fresh);
    await page.locator('#kc-update-email-form [type="submit"]').first().click();
    const link=linkIn(await mail(fresh,'Confirm your new email address'));
    phase='profile address waits for confirmation';
    await page.locator('#back-to-profile').click();
    await field('Email address').getByText(b.email,{exact:true}).waitFor({timeout:15000});
    await field('Email address').getByText('Waiting for '+fresh).waitFor();
    phase='profile address confirmed on another device';
    const phone=await browser.newContext({ignoreHTTPSErrors:true});
    const p=await phone.newPage();
    await p.goto(link);
    const proceed=p.getByRole('link',{name:/proceed|click here/i});
    if(await proceed.isVisible())await proceed.click();
    await field('Email address').getByText(fresh,{exact:true}).waitFor({timeout:15000});
    await field('Email address').getByText(/^Confirmed/).waitFor();
    phase='sign in with the new address';
    await p.goto(origin+'/account/login?to=profile');
    await p.locator('input[name="username"]').fill(fresh);
    await p.locator('input[name="password"]').fill(b.password);
    await p.locator('#kc-login').click();
    await p.locator('.row',{hasText:'Email address'}).getByText(fresh,{exact:true}).waitFor({timeout:15000});
    await phone.close();
  } catch (error) {
    throw new Error('Profile failed at '+phase+'; '+String(error.message).split('\n')[0]);
  }
  console.log('Profile: name, and email address only after confirmation passed.');
  console.log('Account mail: confirmation, first password, password change and password reset passed.');
  }
  await next.close();await b.ctx.close();
  console.log('Real registration, login, credential persistence, delete and user isolation passed.');
}finally{
  // Never wait for the shutdown itself: a browser or connection that lingers kept this process alive for five minutes.
  const closed=await Promise.race([browser?.close().then(()=>true),new Promise(resolve=>setTimeout(resolve,10000,false))]);
  if(closed===false)console.log('Browser did not close within 10 seconds.');
}
// Only reached when everything passed; an error above already ends the process with status 1.
process.exit(0);
