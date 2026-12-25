/* Pages around confirming an address. "Confirm your email address" continues by itself once the address is confirmed, also when that happens on another device. */
(() => {
  function setup() {
    const page = document.body.dataset.pageId;
    const waited = sessionStorage.getItem('verify-email-waiting');
    sessionStorage.removeItem('verify-email-waiting');
    // Confirming a new account on another device moves the sign-up there, so nothing is left to continue here.
    if (page === 'login-error' && waited) { window.location.replace('/oauth/continue'); return; }
    // Message pages such as "Confirmation email sent" have no way back. The profile shows when the new address is active.
    if (page === 'login-info' && !document.querySelector('#kc-info-message a')) {
      const line = document.createElement('p');
      const link = document.createElement('a');
      link.id = 'back-to-profile'; link.href = '/account/profile'; link.textContent = 'Go to my profile';
      line.append(link);
      document.getElementById('kc-info-message')?.append(line);
      return;
    }
    if (page !== 'login-login-verify-email') return;
    sessionStorage.setItem('verify-email-waiting', '1');
    const note = document.createElement('p');
    note.id = 'verify-email-waiting';
    note.textContent = 'This page continues by itself after you confirm.';
    const text = document.querySelector('p.instruction');
    if (text) text.after(note); else document.body.append(note);
    // Load the page itself, not a fetch: once confirmed, the answer is a one-time redirect that signs the user in.
    // Without session_code Keycloak only shows the page again; with it, it would send another mail.
    // Without execution it shows the next step, also when the link was opened in another tab.
    const url = new URL(window.location.href);
    url.searchParams.delete('session_code');
    url.searchParams.delete('execution');
    window.setTimeout(() => window.location.replace(url), 5000);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', setup, {once:true});
  else setup();
})();
