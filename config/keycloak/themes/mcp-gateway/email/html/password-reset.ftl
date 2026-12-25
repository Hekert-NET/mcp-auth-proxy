<#import "template.ftl" as layout>
<@layout.emailLayout title="Reset your password" preview="Choose a new password for your account.">
<@layout.hello/>
<@layout.p>We received a request to choose a new password for your account.</@layout.p>
<@layout.button href=link>Choose a new password</@layout.button>
<@layout.small>This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not ask for this? Then ignore this message; your password stays the same.</@layout.small>
</@layout.emailLayout>
