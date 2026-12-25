<#import "template.ftl" as layout>
<@layout.emailLayout title="Link your ${identityProviderDisplayName} account" preview="Confirm that both accounts are yours.">
<@layout.hello/>
<@layout.p>Someone wants to sign in to your account with <strong>${identityProviderDisplayName}</strong>. Was this you? Then link the accounts.</@layout.p>
<@layout.button href=link>Link accounts</@layout.button>
<@layout.small>This link works for ${linkExpirationFormatter(linkExpiration)}. Was this not you? Then ignore this message; nothing changes.</@layout.small>
</@layout.emailLayout>
