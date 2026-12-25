<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

Confirm that ${newEmail} is the new email address for your account.

${link}

This link works for ${linkExpirationFormatter(linkExpiration)}. Did you not ask for this? Then ignore this message; nothing changes.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
