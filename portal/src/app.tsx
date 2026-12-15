import React,{useEffect,useRef,useState} from 'react';
import {createRoot} from 'react-dom/client';
type Integration={id:string;name:string;url:string;scope:string};
async function api(path:string,method='GET',body?:object){
 const headers:Record<string,string>={'X-Portal-Request':'1'};
 if(body)headers['Content-Type']='application/json';
 return fetch(path,{method,headers,credentials:'same-origin',cache:'no-store',redirect:'error',body:body?JSON.stringify(body):undefined});
}
function Card({item,expired}:{item:Integration;expired:()=>void}){
 const [connected,setConnected]=useState<boolean|null>(null),[busy,setBusy]=useState(false),[message,setMessage]=useState('');
 const key=useRef<HTMLInputElement>(null);
 const path='/account/portal/integrations/'+encodeURIComponent(item.id)+'/credential';
 async function refresh(){try{const r=await api(path);if(r.status===401){expired();return;}if(!r.ok)throw Error();setConnected((await r.json()).connected===true);}catch{setMessage('Could not check credential status.');}}
 useEffect(()=>{void refresh();},[path]);
 async function save(e:React.FormEvent){e.preventDefault();if(!key.current?.value||busy)return;const value=key.current.value;key.current.value='';setBusy(true);setMessage('');
  try{const r=await api(path,'PUT',{value});if(r.status===401){expired();return;}if(!r.ok)throw Error();setConnected(true);setMessage('Credential saved; upstream connectivity has not been tested.');}catch{setMessage('Could not save credential.');}finally{setBusy(false);}}
 async function remove(){if(busy||!window.confirm('Remove this credential?'))return;setBusy(true);setMessage('');
  try{const r=await api(path,'DELETE');if(r.status===401){expired();return;}if(!r.ok)throw Error();setConnected(false);setMessage('Removed. Revoke the upstream key for immediate invalidation.');}catch{setMessage('Could not remove credential.');}finally{setBusy(false);}}
 return <article><div className="row"><h2>{item.name}</h2><span className="status">{connected===null?'Unknown':connected?'Credential saved':'Not configured'}</span></div><label>MCP endpoint</label><code>{item.url}</code><p>OAuth scope: {item.scope}</p><form autoComplete="off" onSubmit={save}><label htmlFor={'key-'+item.id}>{connected?'Replace API key':'Add API key'}</label><input id={'key-'+item.id} ref={key} type="password" autoComplete="new-password" spellCheck={false} required maxLength={4096}/><div className="actions"><button disabled={busy}>Save credential</button>{connected&&<button type="button" className="secondary" disabled={busy} onClick={remove}>Remove</button>}<button type="button" className="secondary" disabled={busy} onClick={refresh}>Refresh</button></div></form><p role="status">{message}</p></article>;
}
function App(){
 const [state,setState]=useState('loading'),[items,setItems]=useState<Integration[]>([]),[message,setMessage]=useState('');
 function expired(){setItems([]);setState('signed-out');}
 async function load(){setState('loading');try{const r=await api('/account/session');if(r.status===401){expired();return;}if(!r.ok)throw Error();setItems((await r.json()).integrations);setState('ready');}catch{setState('error');}}
 useEffect(()=>{void load();},[]);
 async function logout(){try{const r=await api('/account/logout','POST');if(!r.ok)throw Error();expired();}catch{setMessage('Could not sign out.');}}
 return <><header className="row"><div><p className="eyebrow">MCP GATEWAY</p><h1>My integrations</h1></div>{state==='ready'&&<button className="secondary" onClick={logout}>Sign out</button>}</header><p>Connect your own credentials to the MCP integrations available to your account.</p><aside><strong>Development preview.</strong> Credentials are encrypted at rest but decrypted by the gateway when needed. Privileged infrastructure operators are still trusted. Do not use real credentials in an unreviewed deployment.</aside>{state==='loading'&&<p role="status">Loading…</p>}{state==='signed-out'&&<article><h2>Sign in</h2><p>Manage your personal integrations.</p><a className="button" href="/account/login">Sign in with OAuth</a></article>}{state==='error'&&<article><p>Account unavailable.</p><button onClick={load}>Retry</button></article>}{state==='ready'&&items.map(item=><Card key={item.id} item={item} expired={expired}/>)}<p role="status">{message}</p><footer>Signing out closes this gateway session, not the identity provider session. Credentials cannot be displayed after saving.</footer></>;
}
createRoot(document.getElementById('root')!).render(<App/>);
