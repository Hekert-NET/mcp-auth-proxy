// Regression test: real Chromium + actual built portal, with synthetic session/credential endpoints.
// The companion Rust unit test enforces strict same-origin CSRF checks; no real user credentials.
import http from 'node:http';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
const {chromium}=createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE);
let origin, connected=false;
const observed=[];
const credential='/account/portal/integrations/clockify/credential';
const server=http.createServer(async(req,res)=>{
  try {
    if(req.url==='/account/session'){
      res.writeHead(200,{'Content-Type':'application/json','Cache-Control':'no-store'});
      res.end(JSON.stringify({integrations:[{id:'clockify',name:'Clockify',url:origin+'/clockify',scope:'clockify:invoke'}]}));return;
    }
    if(req.url===credential){
      if(req.method==='GET'){
        res.writeHead(200,{'Content-Type':'application/json','Cache-Control':'no-store'});
        res.end(JSON.stringify({connected}));return;
      }
      const chunks=[];for await(const chunk of req)chunks.push(chunk);
      const accepted=req.headers.origin===origin&&req.headers['x-portal-request']==='1';
      observed.push({method:req.method,origin:req.headers.origin,accepted});
      if(!accepted){res.writeHead(403);res.end();return;}
      if(req.method==='PUT'){
        assert.deepEqual(JSON.parse(Buffer.concat(chunks).toString()),{value:'fictional-ci-key'});
        connected=true;
      } else if(req.method==='DELETE'){connected=false;} else {res.writeHead(405);res.end();return;}
      res.writeHead(204);res.end();return;
    }
    // Serve real deployed HTML and assets, including the actual document security headers.
    if(!['/account','/account/assets/app.js','/account/assets/app.css'].includes(req.url)){res.writeHead(404);res.end();return;}
    const upstream=await fetch('http://127.0.0.1:18080'+req.url);
    const headers=Object.fromEntries(upstream.headers);
    delete headers['content-encoding'];delete headers['content-length'];delete headers['transfer-encoding'];
    res.writeHead(upstream.status,headers);res.end(Buffer.from(await upstream.arrayBuffer()));
  }catch{res.writeHead(500);res.end();}
});
await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
origin='http://127.0.0.1:'+server.address().port;
let browser;
try{
  browser=await chromium.launch({headless:true});
  const page=await browser.newPage();
  const response=await page.goto(origin+'/account');
  assert.equal(await response.headerValue('referrer-policy'),'same-origin');
  await page.getByRole('button',{name:/Clockify.*Set up/}).click();
  await page.getByLabel('API key',{exact:true}).fill('fictional-ci-key');
  await page.getByRole('button',{name:'Save & continue'}).click();
  await page.getByText('Your key is saved. We have not checked yet whether it works.',{exact:true}).waitFor();
  assert.deepEqual(observed,[{method:'PUT',origin,accepted:true}]);
  page.once('dialog',dialog=>dialog.accept());
  await page.getByRole('button',{name:'Remove',exact:true}).click();
  await page.getByText('Your key is removed here. Want to stop it completely? Then delete it in the app it came from too.',{exact:true}).waitFor();
  assert.deepEqual(observed,[{method:'PUT',origin,accepted:true},{method:'DELETE',origin,accepted:true}]);
  assert.equal(connected,false);
  console.log('Browser regression passed: save and remove preserve same-origin CSRF headers.');
}finally{
  await browser?.close();
  await new Promise(resolve=>server.close(resolve));
}
