<#import "template.ftl" as layout>
<@layout.emailLayout title="Action needed for your account" preview="Your administrator asks you to update your account.">
<@layout.hello/>
<@layout.p>Your administrator asks you to update your account: <strong><#if requiredActions??><#list requiredActions as a>${msg("requiredAction." + a)}<#sep>, </#list></#if></strong>.</@layout.p>
<@layout.button href=link>Update my account</@layout.button>
<@layout.small>This link works for ${linkExpirationFormatter(linkExpiration)}. Not expecting this? Then ignore this message; nothing changes.</@layout.small>
</@layout.emailLayout>
