<#import "template.ftl" as layout>
<#assign password=((event.getDetail("credential_type"))!"password")=="password">
<@layout.emailLayout title=password?then("Your password is saved","Your sign-in details are saved") preview="Was this you? Then you do not need to do anything.">
<@layout.hello/>
<@layout.p><#if password>A new password was set for your account.<#else>A sign-in method of your account was added or changed.</#if> Was this you? Then you do not need to do anything.</@layout.p>
<@layout.p>You sign in with your username<#if (user.username)?has_content>: <strong>${user.username}</strong></#if>.</@layout.p>
<@layout.when/>
<@layout.small>Was this not you? Choose a new password right away with &ldquo;Forgot password&rdquo; on the sign-in page.</@layout.small>
</@layout.emailLayout>
