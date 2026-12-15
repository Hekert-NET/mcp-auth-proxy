# Account sign-in without SMTP

Keycloak is the only identity broker for both portal and MCP authorization. The portal sends users to Keycloak. Support Google and local username/password. No email requirement, no SMTP, no email-based recovery, no Apple. A local password is unrelated to the user's mailbox.

## Local registration
Install config/keycloak/themes/mcp-gateway in the Keycloak themes directory and select the mcp-gateway login theme in the dedicated realm. This inherits Keycloak's registration flow and adds browser-side password generation and one-time display with explicit save confirmation. The generated password is submitted only to Keycloak over HTTPS; the gateway does not receive it and Keycloak hashes it according to realm policy. The script is UX only; Keycloak must enforce a strong server-side password policy (minimum 20 characters plus upper/lower/digit/special), rate limits, CAPTCHA or another abuse control for registration, brute-force protection and secure sessions. A malicious client can submit a different password meeting the server policy.

Keep registration off until staging tests and abuse protection pass. For the dedicated realm disable Email as username, Login with email, Verify email and Forgot password; set username as required and editable only on registration, make email/firstName/lastName optional in User Profile, remove mandatory Verify Email/Update Profile actions where appropriate. Ensure Google-broker onboarding remains compatible with its profile. Enable password on initial registration form (in registration flow's password-validation configuration if necessary). Enable registration only after confirming the realm accepts username-only accounts. Keycloak 26.x theme must be tested against the actual installed version; no password recovery is possible via email. Offer recovery codes/MFA or a carefully controlled operator recovery procedure separately; do not silently reset accounts based on unverified email.

## ChatGPT connect wizard
The authorization endpoint advertised to MCP clients (`/.well-known/oauth-authorization-server/auth/realms/mcp` and the `openid-configuration` spelling) is the gateway's `/oauth/authorize`, not Keycloak's. It accepts only a registered public profile (`clockify-chatgpt`) with the exact ChatGPT callback and `response_type=code`; anything else gets a 400 page and no redirect. The request is parked server-side for 15 minutes (cookie `__Host-mcp_connect`) and the user goes through `/account/connect`:

1. **Account**: "Do you have an account?" Sign in (username, not email) or create an account (Keycloak registration endpoint).
2. **API key**: if no credential is saved for the integration, the user must enter it; it is stored through the normal encrypted credential API.
3. **Connect**: the unchanged original request is forwarded to Keycloak. The Keycloak SSO session from step 1 is reused, so the user only sees consent and returns to ChatGPT.

A user who already has a saved key skips the wizard completely. "Cancel connection" returns `error=access_denied` with ChatGPT's `state` and the issuer to the exact callback, so ChatGPT does not create an unusable connector. Keycloak still validates the forwarded request (client, callback, PKCE, scopes, consent); the gateway remains a strict resource server and still rejects MCP calls without a saved key.

## Google
Create a Google Cloud OAuth web application client; configure audience/branding. Add the Google identity provider in Keycloak, and enter the exact broker redirect URI shown by Keycloak in Google Cloud. Store client ID/secret only in Keycloak. Request only identity scopes. Require reauthentication or otherwise verified ownership when linking existing accounts; never auto-link by a matching unverified email. Users registered via Google and local accounts must have explicit integration grants, not automatic unrestricted access. Use stable Keycloak subjects. Test both login paths and registration before enabling.

References: https://www.keycloak.org/docs/latest/server_admin/ and https://www.keycloak.org/ui-customization/themes and https://developers.google.com/identity/openid-connect/openid-connect.

No live identity provider changes, Google registration, or SMTP configuration have been performed by this repository.
