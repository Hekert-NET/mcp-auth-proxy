<#ftl output_format="plainText">
<#if (user.firstName)?has_content>Hi ${user.firstName},<#else>Hi,</#if>

Your administrator asks you to update your account: <#if requiredActions??><#list requiredActions as a>${msg("requiredAction." + a)}<#sep>, </#list></#if>.

${link}

This link works for ${linkExpirationFormatter(linkExpiration)}. Not expecting this? Then ignore this message; nothing changes.

--
Automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.
