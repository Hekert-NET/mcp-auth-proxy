# Account sign-in and account mail

Keycloak is the only identity broker for both portal and MCP authorization. The portal sends users to Keycloak, which supports Google and local username/password. Users sign in with their email address when account mail is on, otherwise with a username.

## Local registration
The mcp-gateway login theme inherits Keycloak's registration flow and adds browser-side password generation and one-time display with explicit save confirmation, on sign-up and when choosing a new password. The generated password is submitted only to Keycloak over HTTPS; the gateway does not receive it and Keycloak hashes it according to realm policy. The script is UX only: Keycloak enforces the password policy (minimum 20 characters plus upper/lower/digit/special), brute-force protection and secure sessions. A malicious client can submit a different password meeting the policy.

## Sign-out
"Sign out" ends the portal session and the Keycloak session, and the next sign-in always asks for the password. Connections of MCP clients (offline access) stay; remove those in the client.

## Profile
`/account/profile` shows the name, email address and password. "Change" opens the matching Keycloak form (`kc_action`), so the gateway never changes an account itself. A new address replaces the old one only after the link in the mail to the new address is opened; until then the profile shows both and checks every 5 seconds. The values come from token introspection (`gateway_account`, mappers from `identity-init`) and are not in the tokens. The new address is then also the sign-in name.

## Account mail
Mail is on as soon as `MAIL_API_KEY` is set, together with `MAIL_API_URL` and `MAIL_FROM` (a plain address on a domain that the key may send from). `identity-init` then configures the existing realm on every start:

- the email address is the sign-in name, also for existing accounts that have one; saved API keys and connections stay;
- an email address is required on sign-up and has to be confirmed (link valid for 24 hours); only then the user gets a password. The waiting page checks every 5 seconds and continues by itself. When the link is opened on another device, a new account is finished there and an existing user signs in again on the first device;
- "Forgot password" is available (link valid for 1 hour).

Existing users are asked for an address, or to confirm the one they have, at their next sign-in. Without a key all of this is off and accounts need a username only.

| Mail | When |
|---|---|
| Confirm your email address | after sign-up |
| Confirm your new email address | after changing it on the profile page; sent to the new address |
| Reset your password | "Forgot password" on the sign-in page |
| Your sign-in details are saved | after choosing the first password, and after every change or reset; only to a confirmed address |
| A sign-in method was removed | after removing one |

The templates are in `config/keycloak/themes/mcp-gateway/email` (HTML and plain text); other Keycloak mails use the same layout.

Keycloak only speaks SMTP. The `mailer` service (`src/mailer.rs`) accepts its messages on the internal container network and posts them to `MAIL_API_URL/v1/berichten`, the API of hekert-mail. It uses the fixed sender `MAIL_FROM`, and sends at most 6 messages per recipient and 200 in total per hour, because sign-up and password reset are open to strangers. What exceeds that is dropped and logged without the address. Content and addresses never enter the logs.

## ChatGPT connect wizard
The authorization endpoint advertised to MCP clients (`/.well-known/oauth-authorization-server/auth/realms/mcp` and the `openid-configuration` spelling) is the gateway's `/oauth/authorize`, not Keycloak's. It accepts only a registered public profile (`clockify-chatgpt`) with the exact ChatGPT callback and `response_type=code`; anything else gets a 400 page and no redirect. The request is parked server-side for 15 minutes (cookie `__Host-mcp_connect`) and the user goes through `/account/connect`:

1. **Account**: "Do you have an account?" Sign in or create an account (Keycloak registration endpoint).
2. **API key**: if no credential is saved for the integration, the user must enter it; it is stored through the normal encrypted credential API.
3. **Connect**: the unchanged original request is forwarded to Keycloak. The Keycloak SSO session from step 1 is reused, so the user only sees consent and returns to ChatGPT.

A user who already has a saved key skips the wizard completely. "Cancel connection" returns `error=access_denied` with ChatGPT's `state` and the issuer to the exact callback, so ChatGPT does not create an unusable connector. Keycloak still validates the forwarded request (client, callback, PKCE, scopes, consent); the gateway remains a strict resource server and still rejects MCP calls without a saved key.

## Google
Create a Google Cloud OAuth web application client; configure audience/branding. Add the Google identity provider in Keycloak, and enter the exact broker redirect URI shown by Keycloak in Google Cloud. Store client ID/secret only in Keycloak. Request only identity scopes. Require reauthentication or otherwise verified ownership when linking existing accounts; never auto-link by a matching unverified email. Users registered via Google and local accounts must have explicit integration grants, not automatic unrestricted access. Use stable Keycloak subjects. Test both login paths and registration before enabling.

References: https://www.keycloak.org/docs/latest/server_admin/ and https://www.keycloak.org/ui-customization/themes and https://developers.google.com/identity/openid-connect/openid-connect.
