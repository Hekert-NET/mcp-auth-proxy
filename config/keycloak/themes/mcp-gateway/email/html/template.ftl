<#-- Tables and inline styles on purpose: many mail clients drop stylesheets. No remote images or fonts. -->
<#macro emailLayout title="" preview="">
<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light">
<meta name="supported-color-schemes" content="light">
<title>${title}</title>
</head>
<body style="margin:0;padding:0;background:#f6f8fa;">
<#if preview?has_content><div style="display:none;max-height:0;overflow:hidden;opacity:0;">${preview}</div></#if>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f6f8fa;">
<tr><td align="center" style="padding:32px 16px;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:560px;font-family:Inter,-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;color:#18222e;">
<tr><td style="padding:0 4px 20px;">
<table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr>
<td width="36" height="36" align="center" valign="middle" style="width:36px;height:36px;background:#253549;border-radius:10px;color:#ffffff;font-size:17px;font-weight:700;">M</td>
<td style="padding-left:12px;font-size:17px;font-weight:700;">${realmName!"MCP Gateway"}</td>
</tr></table>
</td></tr>
<tr><td style="background:#ffffff;border:1px solid #e2e6e9;border-radius:14px;padding:32px 28px;font-size:16px;line-height:1.55;">
<#if title?has_content><h1 style="margin:0 0 16px;font-size:24px;line-height:1.25;letter-spacing:-0.02em;color:#18222e;">${title}</h1></#if>
<#nested>
</td></tr>
<tr><td style="padding:20px 4px 0;font-size:13px;line-height:1.5;color:#667384;">This is an automatic message about your ${realmName!"MCP Gateway"} account. Replies are not read.</td></tr>
</table>
</td></tr>
</table>
</body>
</html>
</#macro>
<#macro p><p style="margin:0 0 16px;"><#nested></p></#macro>
<#macro hello><@p>Hi<#if (user.firstName)?has_content> ${user.firstName}</#if>,</@p></#macro>
<#macro button href>
<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="margin:24px 0;"><tr>
<td style="background:#2563eb;border-radius:8px;"><a href="${href}" style="display:inline-block;padding:13px 22px;font-size:16px;font-weight:600;color:#ffffff;text-decoration:none;"><#nested></a></td>
</tr></table>
</#macro>
<#macro small><p style="margin:0 0 10px;font-size:14px;line-height:1.5;color:#667384;"><#nested></p></#macro>
<#macro when>
<#setting time_zone="Europe/Amsterdam">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#f7f9fc;border:1px solid #e2e6e9;border-radius:8px;margin:0 0 16px;font-size:14px;">
<tr><td style="padding:12px 14px 4px;color:#667384;width:90px;">When</td><td style="padding:12px 14px 4px;">${event.date?string("d MMMM yyyy, HH:mm zzz")}</td></tr>
<tr><td style="padding:4px 14px 12px;color:#667384;">IP address</td><td style="padding:4px 14px 12px;">${event.ipAddress!"unknown"}</td></tr>
</table>
</#macro>
