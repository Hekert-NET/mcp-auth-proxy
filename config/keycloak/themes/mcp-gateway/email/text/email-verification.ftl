<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

Welcome! Confirm this email address to finish setting up your account.

${link}

This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not create an account? Then you can ignore this message.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
