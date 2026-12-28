import React,{useEffect,useRef,useState} from 'react';
import {createRoot} from 'react-dom/client';
type Integration={id:string;name:string;url:string;scope:string};
type Status='loading'|'missing'|'saved'|'error';
const details:Record<string,{description:string;initial:string;help?:string}>={
 clockify:{description:'Time tracking & project management',initial:'C',help:'https://clockify.me/help/getting-started/clockify-api'},
 nmbrs:{description:'Read only your own payroll documents and leave',initial:'N'}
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
 async function refresh(){try{const r=await api(path);if(r.status===401){expired();return;}if(!r.ok)throw Error();setStatus((await r.json()).connected===true?'saved':'missing');}catch{setStatus('error');setMessage('Could not check whether your key is saved.');}}
 useEffect(()=>{void refresh();},[path]);
 async function save(e:React.FormEvent){e.preventDefault();if(!key.current?.value||busy)return;const value=key.current.value;key.current.value='';setBusy(true);setMessage('');
  try{const r=await api(path,'PUT',{value});if(r.status===401){expired();return;}if(r.status===403){setMessage('That did not work. Reload this page and try again.');return;}if(!r.ok)throw Error();setStatus('saved');setEditing(false);setMessage('Your key is saved. We have not checked yet whether it works.');}catch{setMessage('Could not save. Enter your key to try again.');}finally{setBusy(false);}}
 async function remove(){if(busy||!window.confirm('Remove your saved key?'))return;setBusy(true);setMessage('');
  try{const r=await api(path,'DELETE');if(r.status===401){expired();return;}if(!r.ok)throw Error();setStatus('missing');setEditing(false);setMessage('Your key is removed here. Want to stop it completely? Then delete it in the app it came from too.');}catch{setMessage('Could not remove your key.');}finally{setBusy(false);}}
 async function copy(){try{await navigator.clipboard.writeText(item.url);setMessage('Link copied.');}catch{setMessage('Copying did not work. Select the link and copy it yourself.');}}
 function toggle(){if(busy)return;setExpanded(!expanded);setEditing(false);setMessage('');}
 const saved=status==='saved', isNmbrs=item.id==='nmbrs', keyLabel=isNmbrs?'Private worker key':'API key';
 return <article className="integration">
  <button className="integration-head" onClick={toggle} disabled={busy} aria-expanded={expanded} aria-controls={'detail-'+item.id}>
   <span className={'mark '+(item.id==='clockify'?'clockify':'')}>{details[item.id]?.initial||item.name.slice(0,1).toUpperCase()}</span><span className="summary"><strong>{item.name}</strong><small>{details[item.id]?.description||'Connect this app'}</small></span>
   <span className={'status '+(saved?'saved':'')}>{status==='loading'?'Checking…':status==='error'?'Unavailable':saved?'Key saved':'Set up'}</span><span className={'chevron '+(expanded?'open':'')} aria-hidden="true">›</span>
  </button>
  {expanded&&<div className="detail" id={'detail-'+item.id}>
   {status==='error'&&<button className="secondary" onClick={refresh}>Try again</button>}
   {status==='missing'&&<form autoComplete="off" onSubmit={save}>
    <h3>Connect {item.name}</h3><p>{isNmbrs?'Use the private worker key provided by the administrator. Never enter your Nmbrs password or browser cookies here.':<>Paste your API key from {item.name}. That is a kind of password that lets us work in {item.name} for you.</>}</p>
    <label htmlFor={'key-'+item.id}>{keyLabel}</label><input id={'key-'+item.id} ref={key} type="password" autoComplete="new-password" spellCheck={false} required maxLength={4096}/>
    {details[item.id]?.help&&<a className="help" href={details[item.id].help} target="_blank" rel="noreferrer">Where do I find my API key? ↗</a>}
    <div className="actions"><button disabled={busy}>{busy?'Saving…':'Save & continue'}</button><button type="button" className="secondary" onClick={toggle} disabled={busy}>Cancel</button></div>
   </form>}
   {saved&&<><h3>Your link</h3><div className="copy-row"><code>{item.url}</code><button className="secondary" onClick={copy}>Copy</button></div>
    <p className="hint">Paste this link in ChatGPT or another AI app and choose OAuth if it asks. Then sign in with this same account.</p>
    <details><summary>Technical details</summary><p>Authentication: OAuth 2.1</p><p>Scope: <code>{item.scope}</code></p><p>{isNmbrs?'Use the dedicated Nmbrs OAuth profile authorized by the administrator. Saved worker key does not mean your separate payroll session is active.':'For ChatGPT, use the pre-registered client ID clockify-mcp and request the displayed scope. The administrator supplies the client secret securely; exact callback URI must match.'}</p></details>
    <div className="credential"><span><strong>Your {keyLabel}</strong><small>Stored safely. We never show it again.</small></span><span aria-hidden="true">••••••••</span></div>
    {!editing?<div className="actions"><button className="secondary" onClick={()=>{setEditing(true);setMessage('');}}>Replace key</button><button className="danger" onClick={remove} disabled={busy}>Remove</button></div>:<form onSubmit={save} autoComplete="off"><label htmlFor={'replace-'+item.id}>New {keyLabel}</label><input id={'replace-'+item.id} type="password" ref={key} autoComplete="new-password" maxLength={4096} required/><div className="actions"><button disabled={busy}>{busy?'Saving…':'Save key'}</button><button type="button" className="secondary" disabled={busy} onClick={()=>setEditing(false)}>Cancel</button></div></form>}
   </>}
   {message&&<p role="status" className="hint">{message}</p>}
  </div>}
 </article>;
}
type Account={username:string;first_name:string;last_name:string;email:string;email_verified:boolean;pending_email:string};
function Brand({children}:{children?:React.ReactNode}){
 return <header className="brand"><a className="brand-name" href="/account"><span className="brand-mark" aria-hidden="true">M</span><strong>MCP Gateway</strong></a>{children&&<div className="actions">{children}</div>}</header>;
}
function Row({label,value,note,change}:{label:string;value:string;note?:React.ReactNode;change?:string}){
 return <div className="row"><span className="summary"><small>{label}</small><strong>{value}</strong>{note}</span>{change&&<a className="button secondary" href={'/account/login?change='+change} aria-label={'Change '+label.toLowerCase()}>Change</a>}</div>;
}
function Profile(){
 const [state,setState]=useState<'loading'|'signed-out'|'error'|'ready'>('loading'),[account,setAccount]=useState<Account>();
 async function load(){try{const r=await api('/account/session');if(r.status===401){setState('signed-out');return;}if(!r.ok)throw Error();setAccount((await r.json()).account);setState('ready');}catch{setState('error');}}
 useEffect(()=>{void load();},[]);
 const pending=state==='ready'?account?.pending_email:'';
 // The new address may be confirmed in another tab or on another device.
 useEffect(()=>{if(!pending)return;const t=setInterval(()=>void load(),5000);return()=>clearInterval(t);},[pending]);
 const name=account?[account.first_name,account.last_name].filter(Boolean).join(' '):'';
 return <><Brand><a className="button secondary" href="/account">Back</a></Brand>
 <section className="heading"><h1>My profile</h1></section>
 {state==='loading'&&<p role="status">Loading…</p>}
 {state==='signed-out'&&<article className="login"><h2>Sign in</h2><p>Your sign-in expired.</p><a className="button" href="/account/login?to=profile">Sign in →</a></article>}
 {state==='error'&&<article className="login"><p>Profile unavailable.</p><button onClick={load}>Try again</button></article>}
 {state==='ready'&&account&&<article className="integration">
  {!account.email&&<Row label="Username" value={account.username}/>}
  <Row label="Name" value={name||'Not set'} change="name"/>
  {account.email&&<Row label="Email address" value={account.email} change="email" note={pending
   ?<small className="pending" role="status">Waiting for {pending}. Open the link in the mail we sent there; until then your current address stays.</small>
   :<small className={account.email_verified?'status saved':'status'}>{account.email_verified?'Confirmed':'Not confirmed'} · you sign in with this address</small>}/>}
  <Row label="Password" value="••••••••" change="password"/>
 </article>}</>;
}
function App(){
 const [state,setState]=useState('loading'),[items,setItems]=useState<Integration[]>([]),[message,setMessage]=useState('');
 function expired(){setItems([]);setState('signed-out');}
 async function load(){setState('loading');try{const r=await api('/account/session');if(r.status===401){expired();return;}if(!r.ok)throw Error();setItems((await r.json()).integrations);setState('ready');}catch{setState('error');}}
 useEffect(()=>{void load();},[]);
 async function logout(){try{const r=await api('/account/logout','POST');if(!r.ok)throw Error();expired();}catch{setMessage('Could not sign out.');}}
 return <><Brand>{state==='ready'&&<><a className="button secondary" href="/account/profile">My profile</a><button className="secondary" onClick={logout}>Sign out</button></>}</Brand>
 <section className="heading"><h1>{state==='signed-out'?'Welcome to MCP Gateway':'My apps'}</h1><p>{state==='signed-out'?'Sign in to connect your apps to ChatGPT and other AI apps.':'Connect an app once. Then use it in ChatGPT and other AI apps.'}</p></section>
 {state==='loading'&&<p role="status">Loading…</p>}
 {state==='signed-out'&&<article className="login"><h2>Sign in</h2><p>Sign in with Google or your email address and password. New here? Create an account on the next screen.</p><a className="button" href="/account/login">Sign in or create account →</a></article>}
 {state==='error'&&<article className="login"><p>Account unavailable.</p><button onClick={load}>Try again</button></article>}
 {state==='ready'&&(items.length?items.map(item=><Card key={item.id} item={item} expired={expired}/>):<p>There are no apps for this account yet.</p>)}
 {message&&<p role="status">{message}</p>}
 <footer><details><summary>How do we handle your keys?</summary><p>Your API keys are encrypted before they are stored and are only decrypted when your connected AI agent needs them to interact with the corresponding service.</p><p>As a matter of policy, service administrators do not access or view your API keys.</p><p>You remain in control and can remove your API keys at any time.</p></details></footer></>;
}
type Connect={integration:{id:string;name:string};signed_in:boolean;saved:boolean};
function Steps({step}:{step:1|2}){
 return <ol className="steps" aria-label="Progress">
  <li className={step===1?'current':'done'}>Account</li>
  <li className={step===2?'current':''}>API key</li>
  <li>Connect</li>
 </ol>;
}
function Cancel({busy}:{busy?:boolean}){
 return <form method="post" action="/oauth/cancel" className="cancel"><button type="submit" className="secondary" disabled={busy}>Cancel connection</button></form>;
}
function Wizard(){
 const [state,setState]=useState<'loading'|'none'|'error'|'ready'>('loading'),[info,setInfo]=useState<Connect>(),[busy,setBusy]=useState(false),[message,setMessage]=useState('');
 const key=useRef<HTMLInputElement>(null);
 async function load(){setState('loading');try{const r=await api('/account/connect/state');if(r.status===404){setState('none');return;}if(!r.ok)throw Error();const v:Connect=await r.json();
  if(v.signed_in&&v.saved){window.location.assign('/oauth/continue');return;}setInfo(v);setState('ready');}catch{setState('error');}}
 useEffect(()=>{void load();},[]);
 async function save(e:React.FormEvent){e.preventDefault();if(!info||!key.current?.value||busy)return;const value=key.current.value;key.current.value='';setBusy(true);setMessage('');
  try{const r=await api('/account/portal/integrations/'+encodeURIComponent(info.integration.id)+'/credential','PUT',{value});
   if(r.status===401){setMessage('Your sign-in expired. Sign in again to continue.');setInfo({...info,signed_in:false});return;}
   if(!r.ok)throw Error();setMessage('Saved. Connecting…');window.location.assign('/oauth/continue');}
  catch{setMessage('Could not save. Enter your key to try again.');}finally{setBusy(false);}}
 const name=info?.integration.name||'your integration';
 const help=info?details[info.integration.id]?.help:undefined;
 return <><Brand/>
 <section className="heading"><h1>Connect ChatGPT{info?' to '+name:''}</h1><p>Two quick steps. ChatGPT only gets access once both are done.</p></section>
 {state==='loading'&&<p role="status">Loading…</p>}
 {state==='error'&&<article className="login"><p>Something went wrong.</p><button onClick={load}>Try again</button></article>}
 {state==='none'&&<article className="login"><h2>No connection in progress</h2><p>This page expired or was opened directly. Start the connection again from ChatGPT.</p><a className="button secondary" href="/account">Go to my account</a></article>}
 {state==='ready'&&info&&!info.signed_in&&<article className="login wizard"><Steps step={1}/>
  <h2>Do you have an account?</h2><p>Sign in with the email address of your MCP Gateway account.</p>
  <div className="actions"><a className="button" href="/account/login">Yes, sign in →</a><a className="button secondary" href="/account/login?create=1">No, create an account</a></div>
  <Cancel/></article>}
 {state==='ready'&&info&&info.signed_in&&<article className="login wizard"><Steps step={2}/>
  <h2>Add your {name} API key</h2><p>ChatGPT uses this key to work in {name} on your behalf. We store it safely and never show it again.</p>
  <form autoComplete="off" onSubmit={save}>
   <label htmlFor="wizard-key">{name} API key</label><input id="wizard-key" ref={key} type="password" autoComplete="new-password" spellCheck={false} required maxLength={4096} autoFocus/>
   {help&&<a className="help" href={help} target="_blank" rel="noreferrer">Where do I find my API key? ↗</a>}
   <div className="actions"><button disabled={busy}>{busy?'Saving…':'Save & connect →'}</button></div>
  </form>
  <Cancel busy={busy}/>
  <p className="hint">Without a key the connection cannot work, so cancelling tells ChatGPT not to create it.</p></article>}
 {message&&<p role="status" className="hint">{message}</p>}</>;
}
createRoot(document.getElementById('root')!).render(window.location.pathname==='/account/connect'?<Wizard/>:window.location.pathname==='/account/profile'?<Profile/>:<App/>);
