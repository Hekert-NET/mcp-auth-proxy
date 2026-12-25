<#import "template.ftl" as layout>
<@layout.emailLayout title="Confirm your email address" preview="One click and your account is ready.">
<@layout.hello/>
<@layout.p>Welcome! Confirm this email address to finish setting up your account.</@layout.p>
<@layout.button href=link>Confirm email address</@layout.button>
<@layout.small>This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not create an account? Then you can ignore this message.</@layout.small>
</@layout.emailLayout>
