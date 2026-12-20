/* FoodPal: progressive enhancement. Every page works without this file; it adds the drawer, the confirm dialog,
   live appearance settings, styled dropdowns, the ingredient combobox, the recipe's step blocks (add, delete, move, drag,
   ingredient links), live filtering, the nutrition finder, the shopping list's check boxes and copy button, photo uploads
   and the print buttons.
   User data is only ever written with textContent / attributes, never innerHTML. */
(() => {
  'use strict';
  const root = document.documentElement;
  root.classList.add('js');

  const $ = (sel, el = document) => el.querySelector(sel);
  const $$ = (sel, el = document) => Array.from(el.querySelectorAll(sel));
  const SVG = 'http://www.w3.org/2000/svg';
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const svg = (name, cls = '') => {
    const s = document.createElementNS(SVG, 'svg');
    s.setAttribute('class', ('i ' + cls).trim());
    s.setAttribute('aria-hidden', 'true');
    s.setAttribute('focusable', 'false');
    const u = document.createElementNS(SVG, 'use');
    u.setAttribute('href', '#i-' + name);
    s.append(u);
    return s;
  };
  const num = (n) => { const s = el('span', 'num', String(n)); return s; };

  // ---------- appearance (theme toggle in the sidebar, settings form) ----------
  const THEMES = ['system', 'light', 'dark'];
  const THEME_ICON = { system: 'monitor', light: 'sun', dark: 'moon' };
  const THEME_NAME = { system: 'System', light: 'Light', dark: 'Dark' };

  const saveAppearance = (data, fallback) => {
    fetch('/settings/appearance', { method: 'POST', body: new URLSearchParams(data), redirect: 'manual' })
      .catch(() => { if (fallback) fallback(); });
  };

  const applyAppearance = (name, value) => {
    if (name === 'theme') root.dataset.theme = value;
    else if (name === 'text_size') root.dataset.size = value;
    else if (name === 'density') root.dataset.density = value;
    else if (name === 'reduce_motion') root.dataset.motion = value === '1' ? 'reduce' : 'auto';
    if (name === 'theme') syncThemeButton();
  };

  const syncThemeButton = () => {
    const form = $('form[data-theme-toggle]');
    if (!form) return;
    const cur = root.dataset.theme || 'system';
    const next = THEMES[(THEMES.indexOf(cur) + 1) % THEMES.length];
    $('input[name=theme]', form).value = next;
    const label = `Theme: ${THEME_NAME[cur]}. Switch to ${THEME_NAME[next]}.`;
    const btn = $('button', form);
    btn.setAttribute('aria-label', label);
    btn.title = label;
    $('use', btn).setAttribute('href', '#i-' + THEME_ICON[cur]);
  };

  const initTheme = () => {
    const form = $('form[data-theme-toggle]');
    if (!form) return;
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const next = $('input[name=theme]', form).value;
      applyAppearance('theme', next);
      const radio = $(`form[data-appearance] input[name=theme][value=${next}]`);
      if (radio) radio.checked = true;
      saveAppearance({ theme: next }, () => form.submit());
    });
  };

  const initAppearanceForm = () => {
    const form = $('form[data-appearance]');
    if (!form) return;
    form.addEventListener('change', (e) => {
      const t = e.target;
      if (!t.name) return;
      const value = t.type === 'checkbox' ? (t.checked ? '1' : '0') : t.value;
      applyAppearance(t.name, value);
      saveAppearance({ [t.name]: value });
    });
    form.addEventListener('submit', (e) => e.preventDefault());
  };

  // Puts an open list below its field when there is room, above it when there is not; it scrolls instead of running off
  // the screen or under a bar. An on-screen keyboard counts as the end of the screen.
  const fitList = (list, at) => {
    list.classList.remove('up');
    list.style.maxHeight = '';
    const edge = (sel, side, none) => { const e = $(sel), b = e && e.getBoundingClientRect(); return b && b.height ? b[side] : none; };
    const vv = window.visualViewport, end = vv ? Math.min(innerHeight, vv.offsetTop + vv.height) : innerHeight;
    const floor = Math.min(end, edge('.statusbar', 'top', end)) - 8;
    const ceil = Math.max(0, edge('.toolbar', 'bottom', 0), edge('.mbar', 'bottom', 0)) + 8;
    const below = floor - at.bottom - 4, above = at.top - ceil - 4;
    const want = list.scrollHeight + 2;
    const up = want > below && above > below;
    list.classList.toggle('up', up);
    const room = up ? above : below;
    if (Math.min(want, list.offsetHeight) > room) list.style.maxHeight = Math.max(room, 96) + 'px';
  };

  // An open list fits again when the window, or the space an on-screen keyboard leaves, changes.
  const refitLists = () => $$('.combo-list:not([hidden]), .dd-list:not([hidden])').forEach((l) => {
    const field = l.parentElement;
    if (field.contains(document.activeElement)) document.activeElement.scrollIntoView({ block: 'nearest' });
    fitList(l, field.getBoundingClientRect());
  });
  addEventListener('resize', refitLists);
  if (window.visualViewport) visualViewport.addEventListener('resize', refitLists);

  // ---------- mobile drawer ----------
  const initDrawer = () => {
    const sidebar = $('#sidebar'), btn = $('.menu-btn'), backdrop = $('.backdrop'), closeBtn = $('.drawer-close');
    if (!sidebar || !btn || !backdrop) return;
    const mq = matchMedia('(max-width: 56.24em)');
    const inertWhenOpen = [$('.main-col'), $('.mbar')];
    let isOpen = false;

    const setOpen = (open) => {
      if (open === isOpen) return;
      isOpen = open;
      sidebar.classList.toggle('open', open);
      backdrop.hidden = !open;
      btn.setAttribute('aria-expanded', String(open));
      inertWhenOpen.forEach((e) => { if (e) e.inert = open; });
      if (open) {
        sidebar.setAttribute('role', 'dialog');
        sidebar.setAttribute('aria-modal', 'true');
        sidebar.setAttribute('aria-label', 'Menu');
        (closeBtn || $('a', sidebar)).focus();
      } else {
        sidebar.removeAttribute('role');
        sidebar.removeAttribute('aria-modal');
        sidebar.removeAttribute('aria-label');
        if (mq.matches) btn.focus();
      }
    };

    btn.addEventListener('click', () => setOpen(!isOpen));
    if (closeBtn) closeBtn.addEventListener('click', () => setOpen(false));
    backdrop.addEventListener('click', () => setOpen(false));
    document.addEventListener('keydown', (e) => {
      if (!isOpen) return;
      if (e.key === 'Escape') { e.preventDefault(); setOpen(false); return; }
      if (e.key !== 'Tab') return;
      const items = $$('a[href], button:not([disabled]), input:not([hidden])', sidebar).filter((x) => x.offsetParent !== null);
      if (!items.length) return;
      const first = items[0], last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    });
    mq.addEventListener('change', () => { if (!mq.matches) setOpen(false); });
  };

  // ---------- styled confirm dialog ----------
  const ask = (message, confirmLabel) => new Promise((resolve) => {
    if (typeof HTMLDialogElement === 'undefined') { resolve(window.confirm(message)); return; }
    // "Delete “X”? This cannot be undone." -> title and detail. The last "? " splits them, so a "?" in a name is safe.
    const cut = message.lastIndexOf('? ');
    const title = cut > 0 ? message.slice(0, cut + 1) : message;
    const detail = cut > 0 ? message.slice(cut + 2) : '';
    const dlg = el('dialog', 'dlg');
    dlg.setAttribute('aria-labelledby', 'dlg-title');
    const body = el('div', 'dlg-body');
    const h = el('h2', '', title);
    h.id = 'dlg-title';
    body.append(h);
    if (detail) { const p = el('p', '', detail); p.id = 'dlg-detail'; body.append(p); dlg.setAttribute('aria-describedby', 'dlg-detail'); }
    const actions = el('div', 'dlg-actions');
    const cancel = el('button', 'btn', 'Cancel');
    cancel.type = 'button';
    const ok = el('button', 'btn danger-solid', confirmLabel);
    ok.type = 'button';
    actions.append(cancel, ok);
    dlg.append(body, actions);
    document.body.append(dlg);
    let answer = false;
    cancel.addEventListener('click', () => dlg.close());
    ok.addEventListener('click', () => { answer = true; dlg.close(); });
    dlg.addEventListener('click', (e) => { if (e.target === dlg) dlg.close(); });
    dlg.addEventListener('close', () => { dlg.remove(); resolve(answer); });
    dlg.showModal();
    cancel.focus();
  });

  const initConfirm = () => {
    document.addEventListener('submit', (e) => {
      const form = e.target;
      if (!(form instanceof HTMLFormElement) || !form.dataset.confirm || form.dataset.confirmed) return;
      e.preventDefault();
      const submitter = e.submitter;
      ask(form.dataset.confirm, form.dataset.confirmLabel || 'Delete').then((yes) => {
        if (!yes) { if (submitter) submitter.focus(); return; }
        form.dataset.confirmed = '1';
        form.requestSubmit(submitter || undefined);
      });
    });
  };

  // ---------- popovers (details.menu) ----------
  const initMenus = () => {
    const menus = () => $$('details.menu[open]');
    document.addEventListener('click', (e) => { menus().forEach((d) => { if (!d.contains(e.target)) d.open = false; }); });
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape') return;
      const open = menus();
      if (!open.length) return;
      open.forEach((d) => { d.open = false; });
      const s = $('summary', open[0]);
      if (s) s.focus();
    });
    $$('details.menu.rename, details.menu.move-menu').forEach((d) => {
      d.addEventListener('toggle', () => { if (d.open) { const f = $('input, .dd-trigger', d) || $('select', d); if (f) { f.focus(); if (f.select) f.select(); } } });
    });
    // A panel hangs from its button; near the edge of a narrow window it moves sideways to stay on the screen.
    const keepInside = (d) => {
      const panel = $('.menu-panel', d);
      if (!d.open || !panel) return;
      panel.style.translate = '';
      const r = panel.getBoundingClientRect(), vw = root.clientWidth;
      const dx = Math.min(0, vw - 8 - r.right) || Math.max(0, 8 - r.left);
      if (dx) panel.style.translate = dx + 'px';
    };
    addEventListener('resize', () => menus().forEach(keepInside));
    $$('details.menu').forEach((d) => {
      d.addEventListener('toggle', () => keepInside(d));
      d.addEventListener('focusout', (e) => { if (e.relatedTarget && !d.contains(e.relatedTarget)) d.open = false; });
    });
  };

  // ---------- sidebar: inline "New folder" ----------
  const initNewFolder = () => {
    const link = $('[data-new-folder]'), form = $('.side-newform');
    if (!link || !form) return;
    const input = $('input', form);
    const show = (on) => { form.hidden = !on; link.hidden = on; if (on) input.focus(); else link.focus(); };
    link.addEventListener('click', (e) => { e.preventDefault(); show(true); });
    form.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.preventDefault(); input.value = ''; show(false); } });
    form.addEventListener('focusout', (e) => {
      if (!form.contains(e.relatedTarget) && !input.value.trim()) { form.hidden = true; link.hidden = false; }
    });
  };

  // ---------- "/" focuses the search box ----------
  const initSlash = () => {
    document.addEventListener('keydown', (e) => {
      if (e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey) return;
      const t = e.target;
      if (t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.matches('[role=combobox]'))) return;
      const input = $('.toolbar .search input');
      if (input) { e.preventDefault(); input.focus(); input.select(); }
    });
  };

  // ---------- recipe view: servings change submits at once ----------
  const initStepper = () => {
    const input = $('form.scale input[name=servings]');
    if (!input) return;
    input.addEventListener('change', () => { if (input.value && Number(input.value) >= 1) input.form.requestSubmit(); });
  };

  // ---------- ingredients list: live filter ----------
  const initIngredientFilter = () => {
    const form = $('form[data-live-filter]'), list = $('#ing-list');
    if (!form || !list) return;
    const input = $('input[type=search]', form);
    const items = $$('li', list), total = items.length;
    const wrap = $('.ing-wrap'), none = $('#no-match'), noneQ = $('#no-match-q'), count = $('#ing-count');
    const apply = () => {
      const raw = input.value.trim(), q = raw.toLowerCase();
      let shown = 0;
      for (const li of items) {
        const hit = !q || li.dataset.name.includes(q);
        li.hidden = !hit;
        if (hit) shown++;
      }
      wrap.hidden = shown === 0;
      none.hidden = shown !== 0;
      noneQ.textContent = raw;
      const label = total === 1 ? ' ingredient' : ' ingredients';
      count.replaceChildren(...(q ? [num(shown), ' of ', num(total), label] : [num(total), label]));
      history.replaceState(null, '', q ? '?q=' + encodeURIComponent(raw) : location.pathname);
    };
    input.addEventListener('input', apply);
    form.addEventListener('submit', (e) => { e.preventDefault(); apply(); });
    if (input.value) apply();
  };

  // ---------- dropdowns: every <select> becomes a button and a listbox ----------
  // The real select stays in the page, hidden: it is what the form submits, and it gets `input` and `change` events when
  // the value changes. Setting select.value from script updates the button. Without script the native select is used.
  // Pattern: ARIA select-only combobox (button role=combobox, ul role=listbox, aria-activedescendant).
  let ddOpen = null; // the one dropdown that is open: { close, owns(node) }
  let ddSeq = 0;
  const valueDesc = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value');
  const indexDesc = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'selectedIndex');

  const enhanceSelect = (sel) => {
    if (sel.dataset.dd || sel.multiple || sel.size > 1 || sel.closest('[data-combo]')) return;
    sel.dataset.dd = '1';
    let wrap = sel.parentElement;
    if (!wrap.classList.contains('select')) {
      wrap = el('div', 'select');
      sel.replaceWith(wrap);
      wrap.append(sel, svg('chevron-down'));
    }
    const base = 'dd-' + (++ddSeq);
    const trigger = el('button', 'dd-trigger');
    trigger.type = 'button';
    trigger.setAttribute('role', 'combobox');
    trigger.setAttribute('aria-haspopup', 'listbox');
    trigger.setAttribute('aria-expanded', 'false');
    trigger.setAttribute('aria-controls', base + '-list');
    // The label's `for` points at the id, so the id moves to the button: clicking the label focuses and opens it.
    if (sel.id) { trigger.id = sel.id; sel.removeAttribute('id'); } else trigger.id = base;
    const value = el('span', 'dd-value');
    trigger.append(value);
    const list = el('ul', 'dd-list');
    list.id = base + '-list';
    list.setAttribute('role', 'listbox');
    list.hidden = true;
    sel.classList.add('dd-native');
    sel.tabIndex = -1;
    sel.setAttribute('aria-hidden', 'true');
    sel.after(trigger);
    wrap.append(list);
    const labels = Array.from(trigger.labels || []);
    const name = labels.map((l) => l.textContent.trim()).join(' ') || sel.getAttribute('aria-label') || '';
    if (!labels.length && name) trigger.setAttribute('aria-label', name);
    if (name) list.setAttribute('aria-label', name);

    let items = [], active = -1, typed = '', typedTimer = 0;
    const isOpen = () => !list.hidden;
    const firstEnabled = () => items.findIndex((it) => !it.opt.disabled);
    const lastEnabled = () => items.map((it) => !it.opt.disabled).lastIndexOf(true);
    const step = (from, dir) => {
      for (let i = from + dir; i >= 0 && i < items.length; i += dir) if (!items[i].opt.disabled) return i;
      return from;
    };

    const makeOption = (opt) => {
      const li = el('li', 'dd-opt');
      li.id = `${base}-o${items.length}`;
      li.setAttribute('role', 'option');
      li.setAttribute('aria-selected', String(opt.selected));
      if (opt.disabled) li.setAttribute('aria-disabled', 'true');
      const text = el('span', 'dd-text', opt.label || opt.text || '\u00a0');
      li.append(text, svg('check'));
      items.push({ opt, li, text });
      return li;
    };
    const render = () => {
      const was = items[active] && items[active].opt;
      items = [];
      const nodes = Array.from(sel.children).map((child) => {
        if (child.tagName !== 'OPTGROUP') return makeOption(child);
        const group = el('li', 'dd-grp'), inner = el('ul'), head = el('li', 'dd-group', child.label);
        group.setAttribute('role', 'presentation');
        head.id = `${base}-g${items.length}`;
        head.setAttribute('role', 'presentation');
        inner.setAttribute('role', 'group');
        inner.setAttribute('aria-labelledby', head.id);
        inner.append(head, ...Array.from(child.children).map(makeOption));
        group.append(inner);
        return group;
      });
      list.replaceChildren(...nodes);
      active = was ? items.findIndex((it) => it.opt === was) : -1;
      if (active >= 0) items[active].li.classList.add('active');
    };
    const sync = () => {
      const o = sel.selectedOptions[0];
      value.textContent = o ? (o.label || o.text) : '';
      trigger.disabled = sel.disabled;
      if (isOpen()) render();
    };

    const setActive = (i, how = 'nearest') => {
      if (items[active]) items[active].li.classList.remove('active');
      active = i;
      const it = items[i];
      if (!it) { trigger.removeAttribute('aria-activedescendant'); return; }
      it.li.classList.add('active');
      trigger.setAttribute('aria-activedescendant', it.li.id);
      // Scroll the list itself; scrollIntoView would also move the page.
      const top = it.li.offsetTop, bottom = top + it.li.offsetHeight;
      if (how === 'center') list.scrollTop = top - (list.clientHeight - it.li.offsetHeight) / 2;
      else if (top < list.scrollTop + 4) list.scrollTop = top - 4;
      else if (bottom > list.scrollTop + list.clientHeight - 4) list.scrollTop = bottom - list.clientHeight + 4;
    };

    const place = () => {
      list.style.left = '';
      const t = trigger.getBoundingClientRect();
      fitList(list, t);
      // Keep it inside the page sideways, whatever the width of the button.
      const vw = document.documentElement.clientWidth, w = list.offsetWidth;
      let dx = 0;
      if (t.left + w > vw - 8) dx = vw - 8 - (t.left + w);
      if (t.left + dx < 8) dx = 8 - t.left;
      if (dx) list.style.left = dx + 'px';
      items.forEach((it) => { it.li.title = it.text.scrollWidth > it.text.clientWidth ? it.text.textContent : ''; });
    };

    const close = () => {
      if (!isOpen()) return;
      list.hidden = true;
      wrap.classList.remove('open');
      trigger.setAttribute('aria-expanded', 'false');
      trigger.removeAttribute('aria-activedescendant');
      if (items[active]) items[active].li.classList.remove('active');
      active = -1;
      typed = '';
      if (ddOpen === api) ddOpen = null;
    };
    const open = () => {
      if (isOpen() || trigger.disabled) return;
      if (ddOpen) ddOpen.close();
      sync();
      render();
      list.hidden = false;
      wrap.classList.add('open');
      trigger.setAttribute('aria-expanded', 'true');
      ddOpen = api;
      place();
      const cur = items.findIndex((it) => it.opt.selected && !it.opt.disabled);
      setActive(cur >= 0 ? cur : firstEnabled(), 'center');
    };
    const commit = (i) => {
      const it = items[i];
      const to = it && !it.opt.disabled && !it.opt.selected ? it.opt.index : -1;
      close(); // first: the list's nodes must stay in the page while the click that chose one bubbles up
      if (to < 0) return;
      indexDesc.set.call(sel, to);
      sync();
      sel.dispatchEvent(new Event('input', { bubbles: true }));
      sel.dispatchEvent(new Event('change', { bubbles: true }));
    };

    // Typing letters jumps to the next option that starts with them (the same letter again cycles).
    const typeahead = (ch) => {
      clearTimeout(typedTimer);
      typed += ch.toLowerCase();
      typedTimer = setTimeout(() => { typed = ''; }, 600);
      const same = [...typed].every((c) => c === typed[0]);
      const needle = same ? typed[0] : typed;
      const from = Math.max(active, 0);
      const order = items.map((_, i) => i);
      const rotated = same ? [...order.slice(from + 1), ...order.slice(0, from + 1)] : [...order.slice(from), ...order.slice(0, from)];
      const hit = rotated.find((i) => !items[i].opt.disabled && (items[i].opt.label || items[i].opt.text).trim().toLowerCase().startsWith(needle));
      if (hit !== undefined) setActive(hit);
    };

    trigger.addEventListener('click', () => {
      if (isOpen()) close(); else open();
      trigger.focus({ preventScroll: true });
    });
    trigger.addEventListener('keyup', (e) => { if (e.key === ' ') e.preventDefault(); }); // no second click from Space (Firefox)
    trigger.addEventListener('keydown', (e) => {
      if (e.ctrlKey || e.metaKey) return;
      const k = e.key;
      if (!isOpen()) {
        if (['ArrowDown', 'ArrowUp', 'Enter', ' ', 'Home', 'End'].includes(k)) {
          e.preventDefault();
          open();
          if (k === 'Home') setActive(firstEnabled()); else if (k === 'End') setActive(lastEnabled());
        } else if (k.length === 1 && !e.altKey) {
          e.preventDefault();
          open();
          typeahead(k);
        }
        return;
      }
      switch (k) {
        case 'ArrowDown': e.preventDefault(); setActive(step(active, 1)); break;
        case 'ArrowUp':
          e.preventDefault();
          if (e.altKey) commit(active); else setActive(step(active, -1));
          break;
        case 'Home': e.preventDefault(); setActive(firstEnabled()); break;
        case 'End': e.preventDefault(); setActive(lastEnabled()); break;
        case 'PageDown': case 'PageUp': {
          e.preventDefault();
          const n = Math.max(1, Math.floor(list.clientHeight / (items[0] ? items[0].li.offsetHeight : 36)) - 1);
          let i = active;
          for (let c = 0; c < n; c++) i = step(i, k === 'PageDown' ? 1 : -1);
          setActive(i);
          break;
        }
        case 'Enter': e.preventDefault(); commit(active); break;
        case ' ':
          e.preventDefault();
          if (typed) typeahead(' '); else commit(active);
          break;
        case 'Escape': e.preventDefault(); e.stopPropagation(); close(); break; // leaves a surrounding menu open
        case 'Tab': commit(active); break; // like a native select: take the highlighted option and move on
        default:
          if (k.length === 1 && !e.altKey) { e.preventDefault(); typeahead(k); }
      }
    });
    trigger.addEventListener('blur', close);

    // The list never takes focus: the button keeps it, so the keyboard keeps working.
    list.addEventListener('mousedown', (e) => e.preventDefault());
    list.addEventListener('mousemove', (e) => {
      const li = e.target instanceof Element && e.target.closest('.dd-opt');
      const i = items.findIndex((it) => it.li === li);
      if (i >= 0 && i !== active && !items[i].opt.disabled) setActive(i);
    });
    list.addEventListener('click', (e) => {
      const li = e.target instanceof Element && e.target.closest('.dd-opt');
      const i = items.findIndex((it) => it.li === li);
      if (i < 0 || items[i].opt.disabled) return;
      commit(i);
      trigger.focus({ preventScroll: true });
    });

    // Keep the button in step with the real select: script setting .value or .selectedIndex, options added or changed,
    // a form reset, an event fired on the select.
    Object.defineProperty(sel, 'value', { configurable: true, get() { return valueDesc.get.call(this); }, set(v) { valueDesc.set.call(this, v); sync(); } });
    Object.defineProperty(sel, 'selectedIndex', { configurable: true, get() { return indexDesc.get.call(this); }, set(v) { indexDesc.set.call(this, v); sync(); } });
    new MutationObserver(sync).observe(sel, { childList: true, subtree: true, attributes: true, attributeFilter: ['selected', 'disabled', 'label', 'value'] });
    sel.addEventListener('change', sync);
    const form = sel.form;
    const onReset = () => {
      if (sel.isConnected) setTimeout(sync, 0); else form.removeEventListener('reset', onReset); // a removed row lets go
    };
    if (form) form.addEventListener('reset', onReset);
    trigger.addEventListener('focus', sync);
    sel.ddSync = sync;

    const api = { close, owns: (node) => wrap.contains(node) || labels.some((l) => l.contains(node)) };
    sync();
  };

  const enhanceSelects = (scope = document) => $$('select', scope).forEach(enhanceSelect);

  const initSelects = () => {
    // A press anywhere else closes the open list without changing anything.
    document.addEventListener('pointerdown', (e) => { if (ddOpen && !ddOpen.owns(e.target)) ddOpen.close(); }, true);
    let width = innerWidth;
    addEventListener('resize', () => { if (innerWidth !== width) { width = innerWidth; if (ddOpen) ddOpen.close(); } });
    // The browser puts remembered form values back (reload, Back) after the buttons were made.
    addEventListener('pageshow', () => $$('select.dd-native').forEach((s) => s.ddSync && s.ddSync()));
    enhanceSelects();
  };

  // ---------- recipe form: ingredient rows and the combobox ----------
  const initRecipeForm = () => {
    const rows = $('#rows'), tpl = $('#row-tpl'), dataEl = $('#ingredients-data');
    if (!rows || !tpl) return;
    let data = { ingredients: [], allergens: [] };
    try { data = JSON.parse(dataEl.textContent); } catch (e) { /* keep the plain selects */ }
    const canCombo = data.ingredients.length > 0 || data.allergens.length > 0;
    const abbr = Object.fromEntries(data.allergens.map((a) => [a[0], a[2]]));
    const allergenName = Object.fromEntries(data.allergens.map((a) => [a[0], a[1]]));
    let seq = 0;
    let pendingCreate = null; // { choose, name } while the "new ingredient" tab is open

    const enhance = (row) => {
      const wrap = $('[data-combo]', row);
      if (!wrap || wrap.dataset.ready || !canCombo) return;
      wrap.dataset.ready = '1';
      const sel = $('select', wrap), selWrap = $('.select', wrap);
      const id = 'combo-' + (++seq);
      const input = el('input', 'combo-input');
      input.type = 'text';
      input.setAttribute('role', 'combobox');
      input.setAttribute('aria-autocomplete', 'list');
      input.setAttribute('aria-expanded', 'false');
      input.setAttribute('aria-controls', id + '-list');
      input.setAttribute('aria-label', 'Ingredient');
      input.autocomplete = 'off';
      input.spellcheck = false;
      input.placeholder = 'Search ingredients';
      const list = el('ul', 'combo-list');
      list.id = id + '-list';
      list.setAttribute('role', 'listbox');
      list.setAttribute('aria-label', 'Ingredients');
      list.hidden = true;
      const live = el('span', 'sr');
      live.setAttribute('role', 'status');
      wrap.append(input, svg('chevron-down'), list, live);
      selWrap.hidden = true;
      sel.tabIndex = -1;

      let opts = [], matches = [], active = -1, typed = false;
      const currentName = () => (sel.value && sel.selectedOptions[0] ? sel.selectedOptions[0].textContent : '');
      input.value = currentName();

      const setValue = (ing) => {
        const v = ing ? String(ing.id) : '';
        if (ing && !Array.from(sel.options).some((o) => o.value === v)) sel.add(new Option(ing.name, v));
        if (sel.value !== v) { sel.value = v; sel.dispatchEvent(new Event('change', { bubbles: true })); }
      };
      const setActive = (i, scroll = true) => {
        if (opts[active]) opts[active].setAttribute('aria-selected', 'false');
        active = i;
        if (i >= 0 && opts[i]) {
          opts[i].setAttribute('aria-selected', 'true');
          input.setAttribute('aria-activedescendant', opts[i].id);
          if (scroll) opts[i].scrollIntoView({ block: 'nearest' });
        } else input.removeAttribute('aria-activedescendant');
      };
      const close = () => {
        list.hidden = true;
        input.setAttribute('aria-expanded', 'false');
        setActive(-1);
      };
      const openList = () => {
        list.hidden = false;
        input.setAttribute('aria-expanded', 'true');
        fitList(list, wrap.getBoundingClientRect());
      };
      const highlight = (parent, name, q) => {
        const i = q ? name.toLowerCase().indexOf(q.toLowerCase()) : -1;
        if (i < 0 || name.toLowerCase().length !== name.length) { parent.textContent = name; return; }
        const m = el('mark', '', name.slice(i, i + q.length));
        parent.append(name.slice(0, i), m, name.slice(i + q.length));
      };
      const render = (q) => {
        const needle = q.trim().toLowerCase();
        matches = data.ingredients.filter((g) => !needle || g.name.toLowerCase().includes(needle));
        // Names starting with the text come first.
        if (needle) matches.sort((a, b) => (b.name.toLowerCase().startsWith(needle) - a.name.toLowerCase().startsWith(needle)));
        matches = matches.slice(0, 60);
        opts = matches.map((g, n) => {
          const li = el('li', 'combo-opt');
          li.id = `${id}-o${n}`;
          li.setAttribute('role', 'option');
          li.setAttribute('aria-selected', 'false');
          const name = el('span', 'o-name');
          highlight(name, g.name, q.trim());
          li.append(name, el('span', 'o-kcal', `${Math.round(g.kcal)} kcal`));
          if (g.allergens.length) {
            const chips = el('span', 'chips');
            chips.title = g.allergens.map((a) => allergenName[a] || a).join(', ');
            g.allergens.slice(0, 3).forEach((a) => chips.append(el('span', 'chip', abbr[a] || a)));
            if (g.allergens.length > 3) chips.append(el('span', 'chip more', '+' + (g.allergens.length - 3)));
            li.append(chips);
          }
          li.addEventListener('click', () => choose(g, true));
          li.addEventListener('mousemove', () => { if (active !== n) setActive(n, false); });
          return li;
        });
        const exact = data.ingredients.some((g) => g.name.toLowerCase() === needle);
        if (needle && !exact) {
          const li = el('li', 'combo-opt create');
          li.id = `${id}-create`;
          li.setAttribute('role', 'option');
          li.setAttribute('aria-selected', 'false');
          li.append(svg('plus'), el('span', 'o-name', `Create “${q.trim()}”…`));
          li.addEventListener('click', () => createNew(q.trim()));
          li.addEventListener('mousemove', () => { const n = opts.indexOf(li); if (active !== n) setActive(n, false); });
          opts.push(li);
        }
        if (!opts.length) {
          const li = el('li', 'combo-opt none', 'No ingredients yet');
          opts = [];
          list.replaceChildren(li);
        } else list.replaceChildren(...opts);
        active = -1;
        live.textContent = matches.length ? `${matches.length} ${matches.length === 1 ? 'ingredient' : 'ingredients'}` : 'No ingredient matches';
      };
      const choose = (g, focusNext) => {
        setValue(g);
        input.value = g.name;
        typed = false;
        close();
        if (focusNext) { const qty = $('input[name=quantity]', row); if (qty) qty.focus(); }
      };
      const createNew = (name) => {
        window.open('/ingredients/new?name=' + encodeURIComponent(name), '_blank', 'noopener');
        pendingCreate = { choose: (g) => choose(g, false), name: name.toLowerCase() };
        live.textContent = 'Opened a new tab to create the ingredient. Come back here when you are done.';
        close();
      };
      const reconcile = () => {
        const t = input.value.trim().toLowerCase();
        if (!t) { setValue(null); input.value = ''; return; }
        const exact = data.ingredients.find((g) => g.name.toLowerCase() === t);
        if (exact) { setValue(exact); input.value = exact.name; } else input.value = currentName();
        typed = false;
      };
      const show = (q) => {
        render(q);
        openList();
        const first = typed && matches.length ? 0 : sel.value ? matches.findIndex((g) => String(g.id) === sel.value) : (matches.length ? 0 : -1);
        if (first >= 0) setActive(first);
      };

      input.addEventListener('input', () => { typed = true; show(input.value); });
      input.addEventListener('click', () => { if (list.hidden) show(typed ? input.value : ''); });
      input.addEventListener('focus', () => input.select());
      input.addEventListener('keydown', (e) => {
        const n = opts.length;
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          if (list.hidden) show(typed ? input.value : '');
          else if (n) setActive((active + 1) % n);
        } else if (e.key === 'ArrowUp') {
          e.preventDefault();
          if (list.hidden) show(typed ? input.value : '');
          else if (n) setActive(active <= 0 ? n - 1 : active - 1);
        } else if (e.key === 'Enter') {
          e.preventDefault(); // never submit the recipe from here
          if (!list.hidden && active >= 0) opts[active].click();
        } else if (e.key === 'Escape') {
          if (!list.hidden) { e.preventDefault(); e.stopPropagation(); close(); input.value = typed ? input.value : currentName(); }
        } else if (e.key === 'Tab') {
          if (!list.hidden && active >= 0 && matches[active]) choose(matches[active], false);
        }
      });
      input.addEventListener('blur', () => { close(); reconcile(); });
      list.addEventListener('mousedown', (e) => e.preventDefault()); // keep focus in the input

      row._combo = { input, choose: (g) => choose(g, false), matchName: (n) => data.ingredients.find((g) => g.name.toLowerCase() === n) };
    };

    $$('.ing-row', rows).forEach(enhance);

    $('#add').addEventListener('click', () => {
      rows.append(tpl.content.cloneNode(true));
      const row = rows.lastElementChild;
      enhance(row);
      enhanceSelects(row);
      const f = $('.combo-input', row) || $('.dd-trigger', row) || $('select', row);
      if (f) f.focus();
    });
    rows.addEventListener('click', (e) => {
      const btn = e.target.closest('.remove');
      if (!btn) return;
      const row = btn.closest('.ing-row');
      const next = row.nextElementSibling || row.previousElementSibling;
      row.remove();
      const f = next ? ($('.combo-input', next) || $('.dd-trigger', next) || $('select', next)) : $('#add');
      if (f) f.focus();
    });

    // After creating an ingredient in the other tab, fetch the list again and pick the new one.
    window.addEventListener('focus', async () => {
      if (!pendingCreate) return;
      const pending = pendingCreate;
      try {
        const r = await fetch('/api/ingredients');
        if (!r.ok) return;
        data.ingredients = (await r.json()).ingredients;
        const made = data.ingredients.find((g) => g.name.toLowerCase() === pending.name);
        if (made) { pending.choose(made); pendingCreate = null; }
      } catch (e) { /* offline: the list stays as it was */ }
    });
  };

  // ---------- recipe form: step blocks ----------
  // Each block is a textarea named "step". Buttons add, delete and move blocks; the grip drags one (Pointer Events, so a mouse,
  // a pen and a finger all work). The ingredient chips put {Name} into the step that had the cursor last.
  const initSteps = () => {
    const list = $('#step-list'), tpl = $('#step-tpl'), addBtn = $('#add-step'), chips = $('#step-chips'), status = $('#step-status'), rows = $('#rows');
    if (!list || !tpl || !addBtn) return;
    const blocks = () => $$('.step-block', list);
    let last = null; // the step textarea that had focus last
    let drag = null;

    // A textarea as tall as its text (rows=1 lets it shrink; the page must not jump while it does).
    const grow = (ta) => {
      const y = scrollY;
      ta.style.height = 'auto';
      ta.style.height = ta.scrollHeight + ta.offsetHeight - ta.clientHeight + 'px';
      if (scrollY !== y) scrollTo(scrollX, y);
    };
    const announce = (msg) => { // clearing first makes a repeated message be read again
      status.textContent = '';
      setTimeout(() => { status.textContent = msg; }, 50);
    };
    const renumber = () => {
      const all = blocks();
      all.forEach((b, i) => {
        $('.step-n', b).textContent = String(i + 1);
        $('textarea', b).setAttribute('aria-label', 'Step ' + (i + 1));
        $('[data-step=up]', b).setAttribute('aria-disabled', String(i === 0)); // stays focusable, so a keyboard user keeps their place
        $('[data-step=down]', b).setAttribute('aria-disabled', String(i === all.length - 1));
      });
    };
    const addBlock = (after) => {
      const li = tpl.content.firstElementChild.cloneNode(true);
      const ta = $('textarea', li);
      ta.rows = 1;
      if (after) after.after(li); else list.append(li);
      renumber();
      grow(ta);
      ta.focus();
      return ta;
    };

    // The page comes with an empty spare block for use without script; with script the "Add step" button does that.
    $$('[data-spare]', list).forEach((li) => { if (blocks().length > 1) li.remove(); });
    $$('textarea', list).forEach((ta) => { ta.rows = 1; grow(ta); });
    renumber();

    addBtn.addEventListener('click', () => addBlock());
    list.addEventListener('input', (e) => { if (e.target.matches('textarea')) grow(e.target); });
    list.addEventListener('focusin', (e) => { if (e.target.matches('textarea')) last = e.target; });
    list.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && e.target.matches('textarea')) {
        e.preventDefault();
        addBlock(e.target.closest('.step-block'));
      }
    });
    list.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-step]');
      if (!btn) return;
      const li = btn.closest('.step-block'), act = btn.dataset.step;
      if (act === 'delete') {
        const next = li.nextElementSibling || li.previousElementSibling;
        li.remove();
        renumber();
        (next ? $('textarea', next) : addBtn).focus();
        announce('Step deleted.');
        return;
      }
      const other = act === 'up' ? li.previousElementSibling : li.nextElementSibling;
      if (!other) return;
      if (act === 'up') other.before(li); else other.after(li);
      renumber();
      btn.focus(); // moving the block dropped the focus
      li.scrollIntoView({ block: 'nearest' });
      announce(`Step moved to position ${blocks().indexOf(li) + 1} of ${blocks().length}.`);
    });
    let raf = 0;
    addEventListener('resize', () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(() => $$('textarea', list).forEach(grow)); });
    addEventListener('pageshow', () => { $$('textarea', list).forEach(grow); refreshChips(); }); // the browser puts remembered text back

    // Drag and drop. The block leaves the list's flow and follows the pointer; a dashed placeholder holds the place it would
    // take. Near the top or bottom edge of the window the page scrolls.
    const EDGE = 72, SPEED = 18; // px from the window edge where scrolling starts, and px per frame right at the edge
    const follow = () => { drag.li.style.top = drag.y - drag.dy - list.getBoundingClientRect().top + 'px'; };
    const place = () => {
      const before = blocks().find((b) => b !== drag.li && drag.y < b.getBoundingClientRect().top + b.offsetHeight / 2);
      if (before) { if (before.previousElementSibling !== drag.ph) before.before(drag.ph); } else if (list.lastElementChild !== drag.ph) list.append(drag.ph);
    };
    const tick = () => {
      const h = innerHeight, y = drag.y;
      const v = y < EDGE ? -(1 - y / EDGE) : y > h - EDGE ? 1 - (h - y) / EDGE : 0;
      drag.raf = 0;
      if (!v) return;
      scrollBy({ top: Math.round(v * SPEED) || Math.sign(v), behavior: 'instant' }); // never smooth: it would lag behind the pointer
      follow();
      place();
      drag.raf = requestAnimationFrame(tick);
    };
    const finish = (id, drop) => {
      if (!drag || id !== drag.id) return;
      const { li, ph } = drag;
      cancelAnimationFrame(drag.raf);
      if (drop) ph.replaceWith(li); else ph.remove();
      li.classList.remove('dragging');
      li.removeAttribute('style');
      root.classList.remove('sorting');
      drag = null;
      renumber();
      if (drop) announce(`Step moved to position ${blocks().indexOf(li) + 1} of ${blocks().length}.`);
    };
    list.addEventListener('pointerdown', (e) => {
      const grip = e.target.closest('.step-grip');
      if (!grip || drag || e.button !== 0 || !e.isPrimary) return;
      e.preventDefault(); // no text selection, no focus change
      const li = grip.closest('.step-block'), r = li.getBoundingClientRect();
      const ph = el('li', 'step-ph');
      ph.setAttribute('aria-hidden', 'true');
      ph.style.height = r.height + 'px';
      li.before(ph);
      li.style.width = r.width + 'px';
      li.classList.add('dragging');
      grip.setPointerCapture(e.pointerId);
      drag = { li, ph, id: e.pointerId, dy: e.clientY - r.top, y: e.clientY, raf: 0 };
      root.classList.add('sorting');
      follow();
    });
    list.addEventListener('pointermove', (e) => {
      if (!drag || e.pointerId !== drag.id) return;
      drag.y = e.clientY;
      follow();
      place();
      if (!drag.raf) drag.raf = requestAnimationFrame(tick);
    });
    list.addEventListener('pointerup', (e) => finish(e.pointerId, true));
    list.addEventListener('pointercancel', (e) => finish(e.pointerId, false));
    document.addEventListener('keydown', (e) => { if (drag && e.key === 'Escape') finish(drag.id, false); });
    document.addEventListener('selectstart', (e) => { if (drag) e.preventDefault(); }); // a drag must not select the page

    // Ingredient chips: the names chosen in the ingredient rows, kept up to date as rows change.
    function refreshChips() {
      const seen = new Set(), names = [];
      if (rows) $$('select[name=ingredient_id]', rows).forEach((sel) => {
        const name = sel.value && sel.selectedOptions[0] ? sel.selectedOptions[0].textContent.trim() : '';
        if (name && !seen.has(name.toLowerCase())) { seen.add(name.toLowerCase()); names.push(name); }
      });
      chips.replaceChildren(...names.map((name) => {
        const b = el('button', 'step-chip', name);
        b.type = 'button';
        b.title = 'Insert {' + name + '} in the step';
        return b;
      }));
    }
    refreshChips();
    if (rows) {
      rows.addEventListener('change', refreshChips);
      new MutationObserver(refreshChips).observe(rows, { childList: true });
    }
    chips.addEventListener('click', (e) => {
      const chip = e.target.closest('.step-chip');
      if (!chip) return;
      const all = blocks();
      const ta = last && last.isConnected ? last : all.length ? $('textarea', all[all.length - 1]) : addBlock();
      const at = ta === last ? [ta.selectionStart, ta.selectionEnd] : [ta.value.length, ta.value.length]; // a block never focused: at its end
      ta.setRangeText('{' + chip.textContent + '}', at[0], at[1], 'end');
      ta.focus();
      grow(ta);
    });
  };

  // ---------- ingredient form: find nutrition data ----------
  const initFinder = () => {
    const q = $('#finder-q'), go = $('#finder-go'), status = $('#finder-status'), list = $('#finder-list'), note = $('#finder-note'), name = $('#name');
    if (!q || !go || !list) return;
    let edited = false, active = -1, hits = [], token = 0, timer = 0;
    const isBarcode = (s) => /^[0-9]{8,14}$/.test(s);

    // The box follows the name field until the user types in it themselves.
    q.addEventListener('input', () => {
      edited = q.value !== '';
      // Names are searched while typing (the list is bundled with the app); a barcode waits for Enter because it goes online.
      clearTimeout(timer);
      timer = setTimeout(() => {
        const term = q.value.trim();
        if (term.length >= 2 && !isBarcode(term)) { search(); return; }
        token++;
        note.hidden = true;
        clear();
        say(isBarcode(term) ? 'Press Enter to look up this barcode on Open Food Facts.' : '');
      }, 120);
    });
    if (name) name.addEventListener('input', () => { if (!edited) q.value = name.value; });

    const setActive = (i) => {
      const items = $$('.hit', list);
      if (items[active]) items[active].setAttribute('aria-selected', 'false');
      active = i;
      if (i >= 0 && items[i]) {
        items[i].setAttribute('aria-selected', 'true');
        q.setAttribute('aria-activedescendant', items[i].id);
        items[i].scrollIntoView({ block: 'nearest' });
      } else q.removeAttribute('aria-activedescendant');
    };
    const clear = () => {
      list.replaceChildren();
      list.hidden = true;
      list.removeAttribute('aria-busy');
      q.setAttribute('aria-expanded', 'false');
      hits = [];
      setActive(-1);
    };
    const say = (...parts) => { status.className = 'finder-status muted'; status.replaceChildren(...parts); };
    const busy = (text) => {
      status.className = 'finder-status muted busy';
      status.textContent = text;
      list.replaceChildren(...[0, 1, 2].map(() => { const s = el('li', 'hit skel'); s.setAttribute('aria-hidden', 'true'); return s; }));
      list.hidden = false;
      list.setAttribute('aria-busy', 'true');
    };

    const fmt = (v) => String(Math.round(v * 10) / 10);
    const pick = (h) => {
      clearTimeout(timer);
      for (const k of ['kcal', 'protein', 'fat', 'carbs']) { const f = $('#' + k); if (f) f.value = fmt(h[k]); }
      if (h.source === 'Open Food Facts') {
        if (name && !name.value.trim() && h.name) name.value = h.name;
        $$('input[name=allergens]').forEach((c) => { c.checked = (h.allergens || []).includes(c.value); });
      }
      clear();
      say();
      note.replaceChildren(svg('circle-check'), el('span', '', `Filled from ${h.source}${h.name ? ': ' + h.name : ''}`));
      note.hidden = false;
      const first = $('#kcal');
      if (first) first.focus();
    };

    const show = (found) => {
      hits = found;
      active = -1;
      q.removeAttribute('aria-activedescendant');
      list.removeAttribute('aria-busy');
      list.replaceChildren(...found.map((h, n) => {
        const li = el('li', 'hit');
        li.id = `hit-${n}`;
        li.setAttribute('role', 'option');
        li.setAttribute('aria-selected', 'false');
        li.append(
          el('span', 'h-name', h.name || '(no name)'),
          el('span', 'h-src', h.source),
          el('span', 'h-macros', `${Math.round(h.kcal)} kcal · P ${fmt(h.protein)} · F ${fmt(h.fat)} · C ${fmt(h.carbs)}`),
        );
        li.addEventListener('mousedown', (e) => e.preventDefault());
        li.addEventListener('click', () => pick(h));
        li.addEventListener('mousemove', () => { if (active !== n) setActive(n); });
        return li;
      }));
      list.hidden = !found.length;
      q.setAttribute('aria-expanded', String(found.length > 0));
    };

    const search = async () => {
      clearTimeout(timer);
      const term = q.value.trim();
      const mine = ++token;
      note.hidden = true;
      if (!term) { clear(); say('Type a name or a barcode first.'); return; }
      const barcode = isBarcode(term);
      if (barcode) { clear(); busy('Looking up the barcode on Open Food Facts…'); }
      try {
        let found;
        if (barcode) {
          const r = await fetch('/api/barcode/' + term);
          if (mine !== token) return;
          if (r.status === 404) { clear(); say('No product found for this barcode. Enter the values by hand.'); return; }
          if (!r.ok) throw new Error(String(r.status));
          found = [{ ...(await r.json()), source: 'Open Food Facts' }];
        } else {
          // Offline and instant, so the old list stays until the new one replaces it.
          const r = await fetch('/api/lookup?q=' + encodeURIComponent(term));
          if (mine !== token) return;
          if (!r.ok) throw new Error(String(r.status));
          found = (await r.json()).map((h) => ({ ...h, source: 'Ciqual' }));
        }
        if (mine !== token) return;
        show(found);
        say(found.length ? `${found.length} ${found.length === 1 ? 'result' : 'results'}. Choose one to fill in the values.` : 'No results. Enter the values by hand.');
      } catch (e) {
        if (mine !== token) return;
        clear();
        say('Lookup failed. Enter the values by hand.');
      }
    };

    go.addEventListener('click', search);
    q.addEventListener('keydown', (e) => {
      const items = $$('.hit', list).filter((x) => !x.classList.contains('skel'));
      if (e.key === 'Enter') {
        e.preventDefault(); // Enter searches; it never saves the form
        if (active >= 0 && hits[active]) pick(hits[active]); else search();
      } else if (e.key === 'ArrowDown' && items.length) {
        e.preventDefault();
        setActive((active + 1) % items.length);
      } else if (e.key === 'ArrowUp' && items.length) {
        e.preventDefault();
        setActive(active <= 0 ? items.length - 1 : active - 1);
      } else if (e.key === 'Escape' && !list.hidden) {
        e.preventDefault();
        clear();
      }
    });
    if (name && !q.value) q.value = name.value;
  };


  // ---------- messages from script ----------
  const flashError = (msg) => {
    const main = $('#main');
    if (!main) return;
    $$('.notice.js-notice', main).forEach((n) => n.remove());
    const n = el('div', 'notice error js-notice');
    n.setAttribute('role', 'alert');
    n.append(svg('alert'), el('span', '', msg));
    main.prepend(n);
    n.scrollIntoView({ block: 'nearest' });
  };
  const toLogin = () => location.assign('/login?next=' + encodeURIComponent(location.pathname + location.search));
  // A fetch the server can recognise as ours: it answers with JSON or 204 instead of a redirect.
  const post = (url, body) => fetch(url, { method: 'POST', body, headers: { 'X-Requested-With': 'fetch' } });

  // ---------- print buttons ----------
  const initPrint = () => {
    $$('[data-print]').forEach((b) => b.addEventListener('click', () => window.print()));
  };

  // ---------- photos ----------
  const PHOTO_MAX = 5 * 1024 * 1024;
  const PHOTO_TYPES = ['image/jpeg', 'image/png', 'image/webp'];

  // Shows the photo card the way the server now has it (version = null: no photo).
  const applyPhoto = (card, version) => {
    const img = $('.photo-thumb img', card), ph = $('.photo-thumb .ph', card);
    const has = Boolean(version);
    if (has) img.src = card.dataset.photoSrc + '?v=' + version;
    img.hidden = !has;
    ph.hidden = has;
    $('.photo-remove', card).hidden = !has;
    $('.file-label', card).textContent = has ? 'Change photo' : 'Add photo';
  };

  // A photo form of the edit page: sent without leaving the page, so nothing typed in the recipe form is lost.
  const sendLive = async (form) => {
    const card = form.closest('[data-photo-card]');
    form.classList.add('busy');
    try {
      // The upload is multipart; the remove button is an ordinary urlencoded form.
      const fields = new FormData(form);
      const r = await post(form.action, form.enctype === 'multipart/form-data' ? fields : new URLSearchParams(fields));
      if (r.status === 401) { toLogin(); return; }
      const data = await r.json().catch(() => ({}));
      if (!r.ok) { flashError(data.error || 'That did not work. Please try again.'); return; }
      $$('.notice.js-notice').forEach((n) => n.remove());
      applyPhoto(card, data.version);
    } catch (e) {
      flashError('Could not reach the server. Please try again.');
    } finally {
      form.classList.remove('busy');
      form.reset();
      delete form.dataset.confirmed;
    }
  };

  const initPhotos = () => {
    document.addEventListener('change', (e) => {
      const input = e.target;
      if (!(input instanceof HTMLInputElement) || input.type !== 'file' || !input.closest('.photo-form')) return;
      const file = input.files && input.files[0];
      const form = input.form;
      if (!file) return;
      // The server checks all of this again; here it only saves a long upload that would be refused.
      if (file.size > PHOTO_MAX) { flashError('That photo is larger than 5 MB. Choose a smaller one.'); form.reset(); return; }
      if (file.type && !PHOTO_TYPES.includes(file.type)) { flashError('That file is not a JPEG, PNG or WebP image.'); form.reset(); return; }
      if (!form.hasAttribute('data-live')) {
        $('.file-label', form).textContent = 'Uploading\u2026';
        form.classList.add('busy');
      }
      form.requestSubmit();
    });
    // Registered after the confirm dialog's listener: a form that asks first is only sent once it is confirmed.
    document.addEventListener('submit', (e) => {
      const form = e.target;
      if (e.defaultPrevented || !(form instanceof HTMLFormElement) || !form.hasAttribute('data-live')) return;
      e.preventDefault();
      sendLive(form);
    });
    $$('.dropzone').forEach((zone) => {
      ['dragenter', 'dragover'].forEach((ev) => zone.addEventListener(ev, () => zone.classList.add('drag')));
      ['dragleave', 'drop'].forEach((ev) => zone.addEventListener(ev, () => zone.classList.remove('drag')));
    });
  };

  // ---------- shopping list ----------
  const copyText = async (text) => {
    if (navigator.clipboard && window.isSecureContext) {
      try { await navigator.clipboard.writeText(text); return true; } catch (e) { /* fall through to the old way */ }
    }
    const box = el('textarea');
    box.value = text;
    box.setAttribute('readonly', '');
    box.style.cssText = 'position:fixed;top:0;left:0;opacity:0';
    document.body.append(box);
    box.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
    box.remove();
    return ok;
  };

  // After "Add" the page comes back at #add. The browser's own jump to the fragment happens after the scripts
  // have run and would drop the focus, so the field is focused once the page has loaded.
  const focusAddBox = () => {
    const focus = () => { const box = $('#shop-name'); if (box) box.focus(); };
    if (document.readyState === 'complete') focus(); else window.addEventListener('load', focus, { once: true });
  };

  const initShopping = () => {
    const open = $('#shop-open'), done = $('#shop-done');
    if (location.hash === '#add') focusAddBox();
    if (!open || !done) return;
    const doneGroup = $('#shop-done-group'), none = $('#shop-none');
    const side = $('.side-item[href="/shopping"] .count');

    const refresh = () => {
      const o = open.children.length, d = done.children.length;
      $$('[data-shop-open-n]').forEach((n) => { n.textContent = o; });
      $$('[data-shop-done-n]').forEach((n) => { n.textContent = d; });
      $$('[data-shop-open]').forEach((n) => n.replaceChildren(num(o), o === 1 ? ' item' : ' items'));
      $$('[data-shop-done]').forEach((n) => n.replaceChildren(num(d), d === 1 ? ' item' : ' items'));
      if (side) side.textContent = o;
      doneGroup.hidden = d === 0;
      none.hidden = o !== 0;
    };

    const setChecked = (li, checked) => {
      const name = $('.shop-name', li).textContent;
      const label = checked ? `Put ${name} back on the list` : `Mark ${name} as bought`;
      li.dataset.checked = checked ? '1' : '0';
      $('input[name=checked]', li).value = checked ? '0' : '1';
      const btn = $('.chk', li);
      btn.setAttribute('aria-checked', String(checked));
      btn.setAttribute('aria-label', label);
      btn.title = label;
      // Back among its group in the order the items were added.
      const target = checked ? done : open, pos = Number(li.dataset.pos);
      const after = Array.from(target.children).find((x) => Number(x.dataset.pos) > pos);
      target.insertBefore(li, after || null);
      refresh();
    };

    document.addEventListener('submit', async (e) => {
      const form = e.target;
      if (!(form instanceof HTMLFormElement) || !form.classList.contains('shop-check')) return;
      e.preventDefault();
      const li = form.closest('.shop-item'), btn = $('.chk', form);
      const want = $('input[name=checked]', form).value;
      if (btn.disabled) return;
      btn.disabled = true;
      try {
        const r = await post(form.action, new URLSearchParams({ checked: want }));
        if (r.status === 401) { toLogin(); return; }
        if (!r.ok) throw new Error(String(r.status));
        setChecked(li, want === '1');
      } catch (err) {
        flashError('Could not update the list. Check your connection and try again.');
      } finally {
        btn.disabled = false;
      }
    });
    // The whole row is a target, not only the little box.
    document.addEventListener('click', (e) => {
      const li = e.target instanceof Element && e.target.closest('.shop-item');
      if (!li || e.target.closest('button, a, form, input')) return;
      $('form.shop-check', li).requestSubmit();
    });

    const copy = $('[data-copy]');
    if (copy) {
      const label = $('span', copy), icon = $('use', copy);
      let timer = 0;
      copy.addEventListener('click', async () => {
        const lines = $$('.shop-item', open).map((li) => {
          const q = $('.shop-qty', li);
          return '- ' + (q ? q.textContent.replace(/\s+/g, ' ').trim() + ' ' : '') + $('.shop-name', li).textContent;
        });
        const ok = lines.length ? await copyText(lines.join('\n')) : null;
        label.textContent = ok === null ? 'Nothing to copy' : ok ? 'Copied' : 'Copy failed';
        if (ok) icon.setAttribute('href', '#i-check');
        clearTimeout(timer);
        timer = setTimeout(() => { label.textContent = 'Copy'; icon.setAttribute('href', '#i-copy'); }, 2000);
      });
    }
  };

  document.addEventListener('DOMContentLoaded', () => {
    initDrawer();
    initConfirm();
    initMenus();
    initTheme();
    initAppearanceForm();
    initNewFolder();
    initSlash();
    initStepper();
    initIngredientFilter();
    initRecipeForm();
    initSteps();
    initSelects();
    initFinder();
    initPhotos();
    initPrint();
    initShopping();
  });
})();
