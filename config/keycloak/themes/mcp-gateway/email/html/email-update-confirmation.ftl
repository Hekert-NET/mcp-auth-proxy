<#import "template.ftl" as layout>
<@layout.emailLayout title="Confirm your new email address" preview="Confirm the new address for your account.">
<@layout.hello/>
<@layout.p>Confirm that <strong>${newEmail}</strong> is the new email address for your account.</@layout.p>
<@layout.button href=link>Confirm new address</@layout.button>
<@layout.small>This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not ask for this? Then ignore this message; nothing changes.</@layout.small>
</@layout.emailLayout>
