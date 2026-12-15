import React,{useEffect,useRef,useState} from 'react';
import {createRoot} from 'react-dom/client';
type Integration={id:string;name:string;url:string;scope:string};
type Status='loading'|'missing'|'saved'|'error';
const details:Record<string,{description:string;initial:string;help?:string}>={
 clockify:{description:'Time tracking & project management',initial:'C',help:'https://clockify.me/help/getting-started/clockify-api'}
};
async function api(path:string,method='GET',body?:object){
 const headers:Record<string,string>={'X-Portal-Request':'1'};
 if(body)headers['Content-Type']='application/json';
 return fetch(path,{method,headers,credentials:'same-origin',mode:'same-origin',referrerPolicy:'same-origin',cache:'no-store',redirect:'error',body:body?JSON.stringify(body):undefined});
}
function Card({item,expired}:{item:Integration;expired:()=>void}){
 const [status,setStatus]=useState<Status>('loading'),[expanded,setExpanded]=useState(false),[editing,setEditing]=useState(false),[busy,setBusy]=useState(false),[message,setMessage]=useState('');
 const key=useRef<HTMLInputElement>(null);
 const path='/account/portal/integrations/'+encodeURIComponent(item.id)+'/credential';
 async function refresh(){try{const r=await api(path);if(r.status===401){expired();return;}if(!r.ok)throw Error();setStatus((await r.json()).connected===true?'saved':'missing');}catch{setStatus('error');setMessage('Could not check credential status.');}}
 useEffect(()=>{void refresh();},[path]);
 async function save(e:React.FormEvent){e.preventDefault();if(!key.current?.value||busy)return;const value=key.current.value;key.current.value='';setBusy(true);setMessage('');
  try{const r=await api(path,'PUT',{value});if(r.status===401){expired();return;}if(r.status===403){setMessage('Request blocked (403). Reload this page and try again.');return;}if(!r.ok)throw Error();setStatus('saved');setEditing(false);setMessage('Credential saved. Connectivity has not been tested.');}catch{setMessage('Could not save. Enter your key to try again.');}finally{setBusy(false);}}
 async function remove(){if(busy||!window.confirm('Remove this credential?'))return;setBusy(true);setMessage('');
  try{const r=await api(path,'DELETE');if(r.status===401){expired();return;}if(!r.ok)throw Error();setStatus('missing');setEditing(false);setMessage('Credential removed. Revoke the upstream key for immediate invalidation.');}catch{setMessage('Could not remove credential.');}finally{setBusy(false);}}
 async function copy(){try{await navigator.clipboard.writeText(item.url);setMessage('MCP URL copied.');}catch{setMessage('Select and copy the URL manually.');}}
 function toggle(){if(busy)return;setExpanded(!expanded);setEditing(false);setMessage('');}
 const saved=status==='saved';
 return <article className="integration">
  <button className="integration-head" onClick={toggle} disabled={busy} aria-expanded={expanded} aria-controls={'detail-'+item.id}>
   <span className={'mark '+(item.id==='clockify'?'clockify':'')}>{details[item.id]?.initial||item.name.slice(0,1).toUpperCase()}</span><span className="summary"><strong>{item.name}</strong><small>{details[item.id]?.description||'MCP integration'}</small></span>
   <span className={'status '+(saved?'saved':'')}>{status==='loading'?'Checking…':status==='error'?'Unavailable':saved?'Credential saved':'Set up'}</span><span className={'chevron '+(expanded?'open':'')} aria-hidden="true">›</span>
  </button>
  {expanded&&<div className="detail" id={'detail-'+item.id}>
   {status==='error'&&<button className="secondary" onClick={refresh}>Try again</button>}
   {status==='missing'&&<form autoComplete="off" onSubmit={save}>
    <h3>Connect {item.name}</h3><p>Paste your personal API key to configure this integration.</p>
    <label htmlFor={'key-'+item.id}>API key</label><input id={'key-'+item.id} ref={key} type="password" autoComplete="new-password" spellCheck={false} required maxLength={4096}/>
    {details[item.id]?.help&&<a className="help" href={details[item.id].help} target="_blank" rel="noreferrer">Where do I find my API key? ↗</a>}
    <div className="actions"><button disabled={busy}>{busy?'Saving…':'Save & continue'}</button><button type="button" className="secondary" onClick={toggle} disabled={busy}>Cancel</button></div>
   </form>}
   {saved&&<><h3>Your MCP endpoint</h3><div className="copy-row"><code>{item.url}</code><button className="secondary" onClick={copy}>Copy</button></div>
    <p className="hint">Add this URL in your MCP client and select OAuth. Sign in with the same gateway account.</p>
    <details><summary>Connection details</summary><p>Authentication: OAuth 2.1</p><p>Scope: <code>{item.scope}</code></p><p>For ChatGPT, use the pre-registered client ID clockify-mcp and request the displayed scope. The administrator supplies the client secret securely; exact callback URI must match.</p></details>
    <div className="credential"><span><strong>Personal API key</strong><small>Encrypted at rest · never displayed</small></span><span aria-hidden="true">••••••••</span></div>
    {!editing?<div className="actions"><button className="secondary" onClick={()=>{setEditing(true);setMessage('');}}>Replace key</button><button className="danger" onClick={remove} disabled={busy}>Remove</button></div>:<form onSubmit={save} autoComplete="off"><label htmlFor={'replace-'+item.id}>New API key</label><input id={'replace-'+item.id} type="password" ref={key} autoComplete="new-password" maxLength={4096} required/><div className="actions"><button disabled={busy}>{busy?'Saving…':'Save key'}</button><button type="button" className="secondary" disabled={busy} onClick={()=>setEditing(false)}>Cancel</button></div></form>}
   </>}
   {message&&<p role="status" className="hint">{message}</p>}
  </div>}
 </article>;
}
function App(){
 const [state,setState]=useState('loading'),[items,setItems]=useState<Integration[]>([]),[message,setMessage]=useState('');
 function expired(){setItems([]);setState('signed-out');}
 async function load(){setState('loading');try{const r=await api('/account/session');if(r.status===401){expired();return;}if(!r.ok)throw Error();setItems((await r.json()).integrations);setState('ready');}catch{setState('error');}}
 useEffect(()=>{void load();},[]);
 async function logout(){try{const r=await api('/account/logout','POST');if(!r.ok)throw Error();expired();}catch{setMessage('Could not sign out.');}}
 return <><header className="brand"><div className="brand-name"><span className="brand-mark" aria-hidden="true">M</span><strong>MCP Gateway</strong></div>{state==='ready'&&<button className="secondary" onClick={logout}>Sign out</button>}</header>
 <section className="heading"><h1>{state==='signed-out'?'Welcome to MCP Gateway':'My integrations'}</h1><p>{state==='signed-out'?'Sign in to connect your tools.':'Connect once. Use your tools in any compatible MCP client.'}</p></section>
 {state==='loading'&&<p role="status">Loading…</p>}
 {state==='signed-out'&&<article className="login"><h2>Sign in</h2><p>Sign in with Google or your username and password. New here? Create an account on the next screen.</p><a className="button" href="/account/login">Sign in or create account →</a></article>}
 {state==='error'&&<article className="login"><p>Account unavailable.</p><button onClick={load}>Try again</button></article>}
 {state==='ready'&&(items.length?items.map(item=><Card key={item.id} item={item} expired={expired}/>):<p>No integrations available for this account.</p>)}
 {message&&<p role="status">{message}</p>}
 <footer><details><summary>Security & privacy</summary><p>Credentials are encrypted at rest but decrypted by the gateway when needed. Privileged infrastructure operators are still trusted. Signing out closes the gateway session, not the identity provider session.</p></details><p>Development preview · Do not enter real credentials in an unreviewed deployment.</p></footer></>;
}
createRoot(document.getElementById('root')!).render(<App/>);
