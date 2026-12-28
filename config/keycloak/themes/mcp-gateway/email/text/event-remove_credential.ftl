<#ftl output_format="plainText">
<#setting time_zone="Europe/Amsterdam">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

A sign-in method was removed from your account. Was this you? Then you do not need to do anything.

When: ${event.date?string("d MMMM yyyy, HH:mm zzz")}
IP address: ${event.ipAddress!"unknown"}

Was this not you? Choose a new password right away with "Forgot password" on the sign-in page.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
