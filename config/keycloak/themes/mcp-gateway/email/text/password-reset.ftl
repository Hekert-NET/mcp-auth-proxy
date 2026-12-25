<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

We received a request to choose a new password for your account.

${link}

This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not ask for this? Then ignore this message; your password stays the same.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
