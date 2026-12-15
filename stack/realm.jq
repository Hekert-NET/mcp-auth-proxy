def trim: rtrimstr("\n");
def audience($value):
  {name:("audience-"+$value),protocol:"openid-connect",protocolMapper:"oidc-audience-mapper",
   config:{"included.custom.audience":$value,"access.token.claim":"true","id.token.claim":"false","introspection.token.claim":"true"}};
def client($id;$secret;$redirect;$scope;$resource):
  {clientId:$id,enabled:true,protocol:"openid-connect",publicClient:false,secret:($secret|trim),
   clientAuthenticatorType:"client-secret",standardFlowEnabled:true,implicitFlowEnabled:false,
   directAccessGrantsEnabled:false,serviceAccountsEnabled:false,fullScopeAllowed:false,
   redirectUris:[$redirect],webOrigins:[],defaultClientScopes:["basic",$scope],optionalClientScopes:[],
   attributes:{"pkce.code.challenge.method":"S256"},
   protocolMappers:[audience($resource),audience("gateway-resource"),{name:"gateway-subject",protocol:"openid-connect",protocolMapper:"oidc-sub-mapper",config:{"access.token.claim":"true","introspection.token.claim":"true"}}]};

{realm:"mcp",enabled:true,displayName:"MCP Gateway",loginTheme:"mcp-gateway",
 attributes:{CreateDefaultClientScopes:"true"},registrationAllowed:true,registrationEmailAsUsername:false,loginWithEmailAllowed:false,
 duplicateEmailsAllowed:false,verifyEmail:false,resetPasswordAllowed:false,editUsernameAllowed:false,
 bruteForceProtected:true,permanentLockout:false,failureFactor:5,waitIncrementSeconds:60,
 sslRequired:"external",accessTokenLifespan:300,ssoSessionIdleTimeout:1800,
 passwordPolicy:"length(20) and upperCase(1) and lowerCase(1) and digits(1) and specialChars(1)",
 clientScopes:[{name:"clockify:credentials",protocol:"openid-connect",attributes:{"include.in.token.scope":"true"}},
               {name:"clockify:invoke",protocol:"openid-connect",attributes:{"include.in.token.scope":"true"}}],
 clients:[
  {clientId:"gateway-resource",enabled:true,protocol:"openid-connect",publicClient:false,
   secret:($resource|trim),clientAuthenticatorType:"client-secret",standardFlowEnabled:false,
   implicitFlowEnabled:false,directAccessGrantsEnabled:false,serviceAccountsEnabled:false,
   defaultClientScopes:[],optionalClientScopes:[]},
  client("gateway-account";$portal;($base+"/account/callback");"clockify:credentials";($base+"/account")),
  client("clockify-mcp";$mcp;"https://chatgpt.com/connector_platform_oauth_redirect";"clockify:invoke";($base+"/clockify"))
 ],
 identityProviders:(if ($google|length)>0 and ($googleSecret|length)>0 then
 [{alias:"google",providerId:"google",enabled:true,trustEmail:false,firstBrokerLoginFlowAlias:"first broker login",
   config:{clientId:$google,clientSecret:$googleSecret,defaultScope:"openid email profile",syncMode:"IMPORT"}}] else [] end)
}
