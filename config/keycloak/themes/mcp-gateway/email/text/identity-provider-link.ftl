<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

Someone wants to sign in to your account with ${identityProviderDisplayName}. Was this you? Then link the accounts.

${link}

This link works for ${linkExpirationFormatter(linkExpiration)}. Was this not you? Then ignore this message; nothing changes.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
