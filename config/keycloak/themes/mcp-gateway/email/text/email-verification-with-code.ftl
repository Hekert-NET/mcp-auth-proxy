<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

Enter this code to confirm your email address: ${code}

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
