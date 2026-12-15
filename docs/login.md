# Account sign-in: Google or email/password

Use Keycloak as the only identity broker for both portal and MCP authorization. The portal sends users to the Keycloak login page; do not collect Google passwords in the gateway. The two options should be Google and email/password (a separate local gateway password, not a mailbox password). No Apple integration is planned.

## Local accounts
In the dedicated realm, enable Email as username, Login with email, Verify email, and Forgot password. Disable duplicate emails; configure SMTP, password policy, brute-force protection and session limits. Start with administrator-provisioned users or invite-only access until authorization and abuse controls have been tested. Enable user registration only after validating registration, verification, role assignment and rate limits. Never grant integration permissions merely because an email address exists.

## Google
Create a Google Cloud project and OAuth web application client; configure external/internal audience and branding as appropriate. In Keycloak add the Google identity provider and copy its exact redirect URI into the Google client's authorized redirects (typically https://auth.example.com/realms/mcp/broker/google/endpoint). Store client ID/secret only in the identity provider, not GitHub. Request only identity scopes (openid, email, profile). Configure safe first-broker-login account linking with reauthentication or verified email ownership; do not silently link accounts solely by a matching email. Keep a stable Keycloak subject across login methods. Test both login paths and existing-account linking. Google consent/publishing requirements depend on the app configuration.

Sources:
- https://www.keycloak.org/docs/latest/server_admin/
- https://developers.google.com/identity/openid-connect/openid-connect

Actual Keycloak configuration and Google client creation are not performed by this repository. No sign-in method is advertised as active until configured by the operator. SMTP and Google credentials must be provided outside source control. No public self-registration until release security gates pass.
