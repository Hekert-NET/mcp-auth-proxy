/* Generates the password on sign-up and when choosing a new one. UX only. Keycloak remains responsible for authorization and password policy. */
(() => {
  function randomPassword() {
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%_-';
    const randomChar = (chars) => {
      const buf = new Uint8Array(1);
      const limit = 256 - (256 % chars.length);
      do { crypto.getRandomValues(buf); } while (buf[0] >= limit);
      return chars[buf[0] % chars.length];
    };
    let value;
    do { value = Array.from({length: 28}, () => randomChar(alphabet)).join(''); }
    while (!/[A-Z]/.test(value) || !/[a-z]/.test(value) || !/[0-9]/.test(value) || !/[!@#$%_-]/.test(value));
    return value;
  }
  function setup() {
    const form = document.getElementById('kc-register-form') || document.getElementById('kc-passwd-update-form');
    if (!form) return;
    const password = form.querySelector('input[name="password"], input[name="password-new"]');
    const confirm = form.querySelector('input[name="password-confirm"]');
    if (!password || !confirm || !window.isSecureContext || !window.crypto?.getRandomValues) return;
    const value = randomPassword();
    password.value = value;
    confirm.value = value;
    password.readOnly = true;
    confirm.readOnly = true;
    // Keep the real named controls in Keycloak's form, but hide their visual rows.
    for (const field of [password, confirm]) {
      const row = field.closest('.pf-v5-c-form__group,.pf-v6-c-form__group,.form-group');
      if (row && !row.querySelector('input[name="username"]')) row.hidden = true;
      else field.type = 'hidden';
    }
    const panel = document.createElement('section');
    const title = document.createElement('h2'); title.textContent = 'Save your password';
    const message = document.createElement('p');
    message.textContent = 'This generated password is shown once. Save it now, for example in your password manager.';
    const output = document.createElement('input'); output.type = 'text'; output.readOnly = true;
    output.value = value; output.setAttribute('aria-label', 'Generated password'); output.autocomplete = 'off';
    const copy = document.createElement('button'); copy.type = 'button'; copy.textContent = 'Copy password';
    copy.addEventListener('click', async () => {
      try { await navigator.clipboard.writeText(output.value); copy.textContent = 'Copied'; }
      catch { output.select(); copy.textContent = 'Select and copy'; }
    });
    const label = document.createElement('label');
    const checked = document.createElement('input'); checked.type = 'checkbox'; checked.required = true;
    label.append(checked, document.createTextNode(' I have saved my password.'));
    panel.append(title, message, output, copy, document.createElement('br'), label);
    const submit = form.querySelector('[type="submit"]');
    const anchor = submit?.closest('.pf-v5-c-form__group,.pf-v6-c-form__group,.form-group') || submit;
    if (anchor && anchor.parentNode && form.contains(anchor)) anchor.parentNode.insertBefore(panel, anchor);
    else form.append(panel);
    form.addEventListener('submit', event => {
      if (!checked.checked) { event.preventDefault(); checked.reportValidity(); return; }
      // Never persist the password in storage or send it to the gateway.
      output.value = '';
    });
    window.addEventListener('pagehide', () => { output.value = ''; password.value = ''; confirm.value = ''; });
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', setup, {once:true});
  else setup();
})();
