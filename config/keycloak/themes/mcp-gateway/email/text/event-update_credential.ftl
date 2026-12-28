<#ftl output_format="plainText">
<#setting time_zone="Europe/Amsterdam">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

<#assign password=((event.getDetail("credential_type"))!"password")=="password"><#if password>A new password was set for your account.<#else>A sign-in method of your account was added or changed.</#if> Was this you? Then you do not need to do anything.

You sign in with<#if (user.username)?has_content> ${user.username}</#if>.

When: ${event.date?string("d MMMM yyyy, HH:mm zzz")}
IP address: ${event.ipAddress!"unknown"}

Was this not you? Choose a new password right away with "Forgot password" on the sign-in page.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
