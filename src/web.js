// Runs inside the page, in a world separate from the page's own scripts.
(() => {
  const K = globalThis.__kovan || (globalThis.__kovan = { all: [] });
  const clean = (s) => (s || '').replace(/[\s\u200b\ufeff]+/g, ' ').trim();
  const cut = (s, n) => (s.length > n ? s.slice(0, n) + '…' : s);
  const root = (el) => el.getRootNode();
  const byId = (el, ids) => ids.split(/\s+/).map((i) => root(el).getElementById?.(i)).filter(Boolean).map((e) => clean(e.innerText || e.textContent)).join(' ');
  // Once hidden, always hidden: not read even if "show password" changes its type.
  const hidden = K.hidden || (K.hidden = new WeakSet());
  const labels = (el) => (el.labels ? [...el.labels] : []).map((l) => { const c = l.cloneNode(true); c.querySelectorAll('select,textarea,option,script,style').forEach((x) => x.remove()); return clean(c.textContent); }).join(' ');
  // What the field asks for: card, code, password… Otherwise 'user' (any text) or ''.
  const wants = (el) => {
    if (!/^(INPUT|SELECT)$/.test(el.tagName) || !/^(text|tel|number|password|email|month|select-one|url|search)$/.test(el.type)) return '';
    const auto = (el.autocomplete || '').toLowerCase();
    if (el.type !== 'search') {
      const words = [el.name, el.id, el.placeholder, el.getAttribute('aria-label'), labels(el)].join(' ').toLowerCase();
      if (/cc-csc/.test(auto) || /cvc|cvv|cvn|security.?code|güvenlik kod/.test(words)) return 'cvc';
      if (/one-time-code/.test(auto) || /one.?time.?(code|pass)|verification.?code|doğrulama kod|onay kod|sms kod|authenticator|2fa|totp|(^|[^a-z])otp([^a-z]|$)/.test(words)) return 'code';
      if (/cc-number/.test(auto) || /card.?(no\b|num)|cc.?num|kart (no\b|num)|kartno|kart_no/.test(words)) return 'number';
      if (/cc-exp-month/.test(auto) || /exp\w*.?(month|mm\b)|(ay|month).{0,12}(son kullan|exp)|son kullanma ay/.test(words)) return 'month';
      if (/cc-exp-year/.test(auto) || /exp\w*.?(year|yy)|son kullanma yıl/.test(words)) return 'year';
      if (/cc-exp/.test(auto) || /expir|exp.?date|son kullanma|\bskt\b/.test(words)) return 'expiry';
      if (/cc-(given-|family-)?name/.test(auto) || /name.?on.?card|card.?holder|kart sahib|kart üzerindeki/.test(words)) return 'holder';
    }
    if (el.type === 'password') return /new-password/.test(auto) ? 'newpassword' : 'password';
    return el.tagName === 'INPUT' && el.type !== 'month' ? 'user' : '';
  };
  const secret = (el) => {
    if (el.tagName === 'INPUT' && (hidden.has(el) || /^(cvc|code|number|password|newpassword)$/.test(wants(el)))) { hidden.add(el); return true; }
    return false;
  };

  K.name = (el) => {
    const labelled = el.getAttribute('aria-labelledby');
    const image = el.querySelector?.('img[alt],svg title,[aria-label]');
    const picks = [
      labelled && byId(el, labelled),
      el.getAttribute('aria-label'),
      el.labels?.length && labels(el),
      /^(submit|button|reset)$/.test(el.type || '') && el.tagName === 'INPUT' && (el.value || el.type),
      !/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) && !el.isContentEditable && (el.innerText || el.textContent),
      el.getAttribute('placeholder') || el.getAttribute('aria-placeholder'),
      image && (image.getAttribute('alt') || image.getAttribute('aria-label') || image.textContent),
      el.title, el.getAttribute('alt'), el.name,
    ];
    return cut(clean(picks.find((p) => p && clean(p))), 120);
  };

  const shown = (el) => {
    const box = el.getBoundingClientRect();
    if (box.width < 2 || box.height < 2) return false;
    const css = getComputedStyle(el);
    return css.visibility !== 'hidden' && css.display !== 'none' && css.opacity !== '0';
  };
  const HANDS = 'a[href],button,input,select,textarea,summary,[contenteditable=""],[contenteditable=true],[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=menuitemcheckbox],[role=menuitemradio],[role=option],[role=combobox],[role=textbox],[role=searchbox],[role=slider],[role=treeitem],[onclick],[tabindex="0"]';
  const kind = (el) => {
    const role = el.getAttribute('role');
    if (role) return role;
    const tag = el.tagName;
    if (tag === 'A') return 'link';
    if (tag === 'SELECT') return 'list';
    if (tag === 'TEXTAREA' || el.isContentEditable) return 'textbox';
    if (tag === 'INPUT') return { submit: 'button', button: 'button', reset: 'button', image: 'button', checkbox: 'checkbox', radio: 'radio', file: 'file field', range: 'slider', date: 'date field', time: 'time field', month: 'month field', week: 'week field', 'datetime-local': 'date and time field', color: 'color field' }[el.type] || (secret(el) ? 'secret field' : 'textbox');
    return tag === 'BUTTON' || tag === 'SUMMARY' ? 'button' : 'item';
  };
  // What Enter does: the form's button, or a message box.
  const sends = (el) => {
    const form = el.form || el.closest?.('form');
    const button = form && [...form.querySelectorAll('button,input[type=submit],input[type=image]')].find((b) => (b.type || 'submit') !== 'button' && b.type !== 'reset');
    if (button) return K.name(button) || 'submit';
    return el.tagName === 'TEXTAREA' || el.isContentEditable ? '(message)' : '';
  };

  // Checks that ask whether a human is there: Kovan does not pass them, it leaves them to the user.
  // '' none; 'asks' waiting; 'done' passed.
  const CHECK = /recaptcha\/(api2|enterprise)\/(anchor|bframe)|hcaptcha\.com|challenges\.cloudflare\.com|arkoselabs\.com|funcaptcha\.com|captcha-delivery\.com|geetest\.com/;
  K.check = () => {
    if (/^(just a moment|bir dakika lütfen|attention required)/i.test(document.title) && document.querySelector('script[src*="/cdn-cgi/challenge-platform/"],#challenge-form,#challenge-running,#cf-challenge-running')) return 'asks';
    const seen = [...document.querySelectorAll('iframe')].filter((f) => CHECK.test(f.src || '') && !/size=invisible/.test(f.src) && shown(f) && f.getBoundingClientRect().height > 40);
    const answers = [...document.querySelectorAll('[name=g-recaptcha-response],[name=h-captcha-response],[name=cf-turnstile-response]')];
    // (The answer of the invisible kinds stays empty and fills by itself: only a visible box makes us wait.)
    const box = seen.length || document.querySelector('.cf-turnstile:not([data-size=invisible])');
    if (!box) return '';
    // While the window with the pictures is open the box's old answer is not valid.
    const open = seen.some((f) => /bframe/.test(f.src) && f.getBoundingClientRect().height > 150);
    return !open && answers.some((a) => a.value) ? 'done' : 'asks';
  };

  K.read = (first) => {
    K.all = [];
    const lines = [];
    let text = '';
    const flush = () => { const t = clean(text); if (t) lines.push(cut(t, 5000)); text = ''; };
    const walk = (node, inside) => {
      if (node.nodeType === 3) { if (!inside) text += node.nodeValue; return; }
      if (node.nodeType !== 1 && node.nodeType !== 11) return;
      const el = node.nodeType === 1 ? node : null;
      let hand = inside;
      if (el) {
        if (/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD|SVG|svg|CANVAS|VIDEO|AUDIO|OBJECT)$/.test(el.tagName)) return;
        if (el.getAttribute('aria-hidden') === 'true' && !el.matches(HANDS)) return;
        const css = getComputedStyle(el);
        if (css.display === 'none' || css.visibility === 'hidden' && !el.children.length) return;
        if (el.tagName === 'BR') { flush(); return; }
        if (el.tagName === 'IFRAME') { flush(); try { const d = el.contentDocument; if (d?.body && shown(el)) walk(d.body, null); } catch {} return; }
        const own = el.matches(HANDS) && (shown(el) || el.type === 'file' || (/^(checkbox|radio)$/.test(el.type) && el.labels?.length));
        // A button inside a button is listed separately; text inside it is its name.
        if (own && !(inside && el.matches('[tabindex="0"],[onclick]') && !el.matches('a,button,input,select,textarea,[role]'))) {
          flush();
          const n = first + K.all.length;
          const name = K.name(el), what = kind(el);
          K.all.push({ el, name });
          let line = `[${n}] ${what} "${name}"`;
          if (what === 'link') { try { const u = new URL(el.href); line += ` → ${u.origin === location.origin ? cut(u.pathname + u.search, 60) : u.host}`; } catch {} }
          if (el.tagName === 'SELECT') line += ` = "${clean(el.selectedOptions[0]?.text)}" of: ${cut([...el.options].slice(0, 40).map((o) => clean(o.text)).join(' | '), 400)}`;
          else if (what === 'secret field') line += el.value ? ' (filled)' : ' (empty; web_fill fills it)';
          else if (/^(checkbox|radio)$/.test(el.type)) line += el.checked ? ' (on)' : ' (off)';
          else if (/textbox|combobox|searchbox|(date|time|month|week|color) field/.test(what)) line += ` = "${cut(clean(el.value ?? el.innerText), 200)}"`;
          for (const [key, say] of [['aria-expanded', 'open'], ['aria-selected', 'selected'], ['aria-checked', 'on']]) if (el.getAttribute(key) === 'true') line += ` (${say})`;
          if (el.disabled || el.getAttribute('aria-disabled') === 'true') line += ' (disabled)';
          lines.push(line);
          if (/^(SELECT|INPUT|TEXTAREA)$/.test(el.tagName) || el.isContentEditable) return;
          hand = el;
        }
        const block = /^(block|flex|grid|table|list-item|table-row)$/.test(css.display);
        if (block && !inside) flush();
        const h = /^H([1-6])$/.exec(el.tagName);
        if (h && !hand) { const t = clean(el.innerText); if (t && !el.querySelector(HANDS)) { lines.push('#'.repeat(+h[1]) + ' ' + cut(t, 200)); return; } }
        if (el.tagName === 'IMG' && !hand && clean(el.alt)) text += ` (picture: ${cut(clean(el.alt), 100)}) `;
        if (/^T[DH]$/.test(el.tagName) && clean(text)) text += ' | ';
        if (el.shadowRoot) walk(el.shadowRoot, hand);
        const kids = el.tagName === 'SLOT' && el.assignedNodes().length ? el.assignedNodes() : el.childNodes;
        for (const kid of kids) walk(kid, hand);
        if (block && !inside && !/^T[DH]$/.test(el.tagName)) flush();
      } else for (const kid of node.childNodes) walk(kid, hand);
    };
    if (document.body) walk(document.body, null);
    flush();
    // Repeating the same line in a row says nothing.
    const text2 = lines.filter((l, i) => l !== lines[i - 1]).join('\n');
    return JSON.stringify({ title: document.title, url: location.href, text: text2, names: K.all.map((a) => a.name), count: K.all.length, check: K.check(), origin: location.origin, login: K.all.some((a) => /^(password|newpassword)$/.test(wants(a.el))) });
  };

  const get = (n, name) => {
    const one = K.all[n];
    if (!one || !one.el.isConnected) return { gone: 'that element is no longer on the page: read the page again' };
    if (K.name(one.el) !== name) return { gone: `that element changed (it is now "${K.name(one.el)}"): read the page again` };
    return one;
  };
  // Before asking: what it is and what Enter would do.
  K.about = (n, name) => {
    const one = get(n, name);
    if (one.gone) return JSON.stringify(one);
    const el = one.el;
    return JSON.stringify({ secret: secret(el), sends: sends(el), file: el.type === 'file', kind: kind(el), url: location.href, wants: wants(el), origin: location.origin, single: el.maxLength === 1 });
  };
  // The point to click; if something covers it, it is clicked directly.
  K.spot = (n, name) => {
    const one = get(n, name);
    if (one.gone) return JSON.stringify(one);
    let el = one.el;
    if (/^(checkbox|radio)$/.test(el.type) && !shown(el) && el.labels?.length) el = el.labels[0];
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    const box = [...el.getClientRects()].find((r) => r.width > 1 && r.height > 1) || el.getBoundingClientRect();
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    let hit = root(el).elementFromPoint?.(x, y);
    const free = window === window.top && el.ownerDocument === document && hit && (el.contains(hit) || hit.contains(el) || hit.shadowRoot?.contains(el));
    return JSON.stringify({ x, y, free });
  };
  K.press = (n) => { const el = K.all[n].el; el.focus?.(); el.click(); return '{}'; };
  K.fill = (n, name, value) => {
    const one = get(n, name);
    if (one.gone) return JSON.stringify(one);
    const el = one.el;
    el.scrollIntoView({ block: 'center', behavior: 'instant' });
    if (el.tagName === 'SELECT') {
      const low = (s) => clean(s).toLocaleLowerCase('tr');
      const pick = [...el.options].find((o) => low(o.text) === low(value)) || [...el.options].find((o) => low(o.text).includes(low(value))) || [...el.options].find((o) => /^\d+$/.test(value) && [o.value, clean(o.text)].some((v) => /^\d+$/.test(v) && (+v === +value || +v === +value % 100)));
      if (!pick) return JSON.stringify({ gone: 'the list has no such entry' });
      el.value = pick.value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return JSON.stringify({ done: true });
    }
    if (/^(date|time|month|week|datetime-local|color|range)$/.test(el.type)) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, value);
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return JSON.stringify(el.value ? { done: true } : { gone: `not a ${el.type} the field takes (dates are written 2026-12-31)` });
    }
    el.focus();
    if (el.select && !el.isContentEditable) el.select();
    else { const s = root(el).getSelection?.() || getSelection(); s.selectAllChildren(el); }
    return '{}';
  };
  // Card and code fields should show dots on screen: the screenshot goes to the model too.
  K.veil = (n, hide) => { const el = K.all[n].el; if (hide) hidden.add(el); if (secret(el)) el.style.setProperty('-webkit-text-security', 'disc', 'important'); return JSON.stringify({ filled: !!el.value }); };
  K.now = (n) => { const el = K.all[n]?.el; return JSON.stringify({ value: clean(el?.value ?? el?.innerText).length }); };
  return 'ok';
})()
