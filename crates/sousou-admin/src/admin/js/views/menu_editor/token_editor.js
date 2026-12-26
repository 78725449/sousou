import { h, safeUrl } from '../../core.js';
import { editorState } from './state.js';

const TG_EDITOR_TAGS = {
  b: { dom: 'strong', group: 'b' }, strong: { dom: 'strong', group: 'b' },
  i: { dom: 'em', group: 'i' }, em: { dom: 'em', group: 'i' },
  u: { dom: 'u', group: 'u' },
  s: { dom: 's', group: 's' }, strike: { dom: 's', group: 's' }, del: { dom: 's', group: 's' },
  code: { dom: 'code', group: 'code' },
  pre: { dom: 'pre', group: 'pre' },
  blockquote: { dom: 'blockquote', group: 'blockquote' },
  a: { dom: 'a', group: 'a' },
};

const liveEditors = new Set();

function configVarDefs() {
  const raw = editorState.schema && editorState.schema.body_vars ? editorState.schema.body_vars : {};
  const list = Array.isArray(raw.config) ? raw.config : [];
  return list.map((v) => ({ ...v, key: String(v.key || '').trim(), kind: 'config' }));
}

function dynamicVarDefs() {
  const list = editorState.catalog && Array.isArray(editorState.catalog.variables)
    ? editorState.catalog.variables : [];
  return list.map((v) => ({
    key: String(v.key || '').trim(),
    label: v.title || v.key || '',
    description: v.description || '',
    kind: 'dynamic',
    css_class: '',
  }));
}

function canonicalVarKey(raw) {
  return String(raw || '').trim();
}

function varSpecsForTemplate(_templateKey, dynamicKeys = null) {
  const config = configVarDefs();
  let dynamic = [];
  if (Array.isArray(dynamicKeys)) {
    const keys = new Set(dynamicKeys.map(canonicalVarKey));
    dynamic = dynamicVarDefs().filter((v) => keys.has(v.key));
  }
  return { config, dynamic };
}

function varMap(dynamicKeys = null) {
  const map = new Map();
  const defs = varSpecsForTemplate('', dynamicKeys);
  for (const v of [...defs.config, ...defs.dynamic]) if (v.key) map.set(v.key, v);
  return map;
}

function brandConfig() {
  return (editorState.data && editorState.data.brand) || (editorState.schema && editorState.schema.brand) || {};
}

function brandConfigValue(spec) {
  const brand = brandConfig();
  const field = spec && spec.brand_field ? String(spec.brand_field) : '';
  return field ? String(brand[field] == null ? '' : brand[field]) : '';
}

/** 纯文本场景：按 schema.body_vars.config 的 brand_field 展开配置变量。 */
export function expandBrandText(raw) {
  const map = new Map(configVarDefs().map((v) => [v.key, v]));
  return String(raw == null ? '' : raw).replace(/\{([^{}\n]{1,32})\}/g, (full, name) => {
    const spec = map.get(name);
    return spec ? brandConfigValue(spec) : full;
  });
}

function collectVarValues(templateKey, extraVars, preview) {
  const out = {};
  for (const v of configVarDefs()) out[v.key] = brandConfigValue(v);
  const pv = typeof preview === 'function' ? preview() : editorState.preview;
  if (pv && Array.isArray(pv.body_vars)) {
    for (const v of pv.body_vars) {
      if (v && v.key) out[canonicalVarKey(v.key)] = String(v.value == null ? '' : v.value);
    }
  }
  const extra = typeof extraVars === 'function' ? extraVars() : extraVars;
  if (extra && typeof extra === 'object') {
    for (const [k, v] of Object.entries(extra)) out[canonicalVarKey(k)] = String(v == null ? '' : v);
  }
  return out;
}

function decodeEntities(text) {
  return String(text == null ? '' : text)
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&#x27;/g, "'")
    .replace(/&amp;/g, '&');
}

function escapeTgText(txt) {
  return String(txt).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function escapeTgAttr(txt) {
  return String(txt).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function plainText(raw) {
  const stripped = String(raw == null ? '' : raw)
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]+>/g, '');
  return decodeEntities(stripped).replace(/\u00a0/g, ' ');
}

export function createTokenEditor({
  value = '', placeholder = '', ariaLabel = '页面正文', templateKey = 'root', extraVars = null,
  preview = null, compact = false, dynamicKeys = null, onInput, onBlur,
} = {}) {
  const specs = varMap(dynamicKeys);
  let varValues = collectVarValues(templateKey, extraVars, preview);
  const editor = h('div', {
    class: 'bot-token-editor' + (compact ? ' is-compact' : ''),
    contenteditable: 'true',
    role: 'textbox',
    'aria-multiline': 'true',
    'aria-label': ariaLabel,
    'data-placeholder': placeholder || '',
    spellcheck: 'false',
  });
  const wrap = h('div', { class: 'bot-body-editor' }, editor);
  let composing = false;
  let savedRange = null;

  const tokenDisplayText = (key) => {
    const raw = varValues[key];
    const text = plainText(String(raw == null ? '' : raw));
    if (!text.trim()) return key;
    return text.replace(/\n{3,}/g, '\n\n');
  };

  const decorateToken = (span) => {
    const key = span.dataset.token || '';
    const spec = specs.get(key);
    const raw = plainText(String(varValues[key] == null ? '' : varValues[key])).trim();
    span.textContent = tokenDisplayText(key);
    span.title = `${spec ? (spec.label || key) + ' · ' + key : key}${spec && spec.description ? ' · ' + spec.description : ''}${raw ? ' · 当前内容：' + (raw.length > 120 ? raw.slice(0, 120) + '…' : raw) : ' · 未配置 / 暂无内容'}`;
  };

  const tokenSpan = (rawKey) => {
    const canonical = canonicalVarKey(rawKey);
    const spec = specs.get(canonical);
    const span = document.createElement('span');
    const cls = (spec && spec.css_class) || (spec && spec.kind === 'dynamic' ? 'var-dynamic' : 'var-config');
    span.className = `bot-token ${cls}`;
    span.setAttribute('contenteditable', 'false');
    span.dataset.token = canonical;
    decorateToken(span);
    return span;
  };

  const appendPlainText = (container, text) => {
    const decoded = decodeEntities(String(text == null ? '' : text));
    if (decoded) container.append(document.createTextNode(decoded));
  };

  const appendParsed = (parent, text) => {
    const str = String(text == null ? '' : text).replace(/\r\n/g, '\n');
    const stack = [{ group: '', el: parent }];
    const cur = () => stack[stack.length - 1].el;
    let i = 0;
    while (i < str.length) {
      const rest = str.slice(i);
      const special = rest.search(/[<{]/);
      if (special < 0) { appendPlainText(cur(), rest); break; }
      if (special > 0) { appendPlainText(cur(), rest.slice(0, special)); i += special; continue; }
      if (str[i] === '<') {
        const tm = /^<(\/?)([a-zA-Z0-9]+)([^>]*)>/.exec(rest);
        if (tm) {
          const closing = tm[1] === '/';
          const rawTag = tm[2].toLowerCase();
          if (rawTag === 'br') {
            cur().append(document.createElement('br'));
            i += tm[0].length;
            continue;
          }
          const spec = TG_EDITOR_TAGS[rawTag];
          if (spec) {
            i += tm[0].length;
            if (!closing) {
              const el = document.createElement(spec.dom);
              if (rawTag === 'a') {
                const hm = /href\s*=\s*["']([^"']+)["']/i.exec(tm[3] || '');
                const href = hm ? safeUrl(hm[1]) : null;
                if (href) {
                  el.setAttribute('href', href);
                  el.setAttribute('target', '_blank');
                  el.setAttribute('rel', 'noopener noreferrer');
                }
              }
              cur().append(el);
              stack.push({ group: spec.group, el });
            } else {
              for (let k = stack.length - 1; k >= 1; k -= 1) {
                if (stack[k].group === spec.group) { stack.length = k; break; }
              }
            }
            continue;
          }
        }
        appendPlainText(cur(), '<');
        i += 1;
        continue;
      }
      const tm = /^\{([^{}\n]{1,32})\}/.exec(rest);
      if (tm) {
        const canonical = canonicalVarKey(tm[1]);
        if (specs.has(canonical)) {
          cur().append(tokenSpan(canonical));
          i += tm[0].length;
          continue;
        }
      }
      appendPlainText(cur(), '{');
      i += 1;
    }
  };

  const serializeChildren = (node) => {
    let out = '';
    for (const child of node.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        const raw = (child.nodeValue || '').replace(/\u200b/g, '').replace(/\u00a0/g, ' ');
        out += escapeTgText(raw);
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        if (child.classList.contains('bot-token')) {
          out += '{' + (child.dataset.token || child.textContent || '') + '}';
        } else if (child.tagName === 'BR') {
          out += '<br>';
        } else if (child.tagName === 'STRONG' || child.tagName === 'B') {
          out += '<b>' + serializeChildren(child) + '</b>';
        } else if (child.tagName === 'EM' || child.tagName === 'I') {
          out += '<i>' + serializeChildren(child) + '</i>';
        } else if (child.tagName === 'U') {
          out += '<u>' + serializeChildren(child) + '</u>';
        } else if (child.tagName === 'S' || child.tagName === 'STRIKE' || child.tagName === 'DEL') {
          out += '<s>' + serializeChildren(child) + '</s>';
        } else if (child.tagName === 'CODE') {
          out += '<code>' + serializeChildren(child) + '</code>';
        } else if (child.tagName === 'PRE') {
          out += '<pre>' + serializeChildren(child) + '</pre>';
        } else if (child.tagName === 'BLOCKQUOTE') {
          out += '<blockquote>' + serializeChildren(child) + '</blockquote>';
        } else if (child.tagName === 'A') {
          const href = escapeTgAttr(child.getAttribute('href') || '');
          out += `<a href="${href}">${serializeChildren(child)}</a>`;
        } else {
          const isBlock = child.tagName === 'DIV' || child.tagName === 'P';
          if (isBlock && out && !out.endsWith('\n')) out += '\n';
          out += serializeChildren(child);
        }
      }
    }
    return out;
  };

  const serialize = () => serializeChildren(editor);
  const syncEmpty = () => editor.classList.toggle('is-empty', serialize().length === 0);
  const emit = () => {
    syncEmpty();
    if (onInput) onInput(serialize());
  };

  const saveSelection = () => {
    const sel = window.getSelection();
    if (!sel || !sel.rangeCount) return;
    const r = sel.getRangeAt(0);
    if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) savedRange = r.cloneRange();
  };
  const currentRange = () => {
    const sel = window.getSelection();
    if (sel && sel.rangeCount) {
      const r = sel.getRangeAt(0);
      if (editor.contains(r.startContainer) && editor.contains(r.endContainer)) return r.cloneRange();
    }
    if (savedRange && editor.contains(savedRange.startContainer)) return savedRange.cloneRange();
    const end = document.createRange();
    end.selectNodeContents(editor);
    end.collapse(false);
    return end;
  };
  const setCaretAfter = (node) => {
    const sel = window.getSelection();
    if (!sel) return;
    sel.removeAllRanges();
    const r = document.createRange();
    if (node && node.parentNode) r.setStartAfter(node);
    else { r.selectNodeContents(editor); r.collapse(false); }
    r.collapse(true);
    sel.addRange(r);
    savedRange = r.cloneRange();
  };
  const insertText = (text) => {
    if (!text) return;
    const r = currentRange();
    r.deleteContents();
    const tn = document.createTextNode(String(text).replace(/\r\n/g, '\n'));
    r.insertNode(tn);
    editor.focus();
    setCaretAfter(tn);
    emit();
  };
  const insertParsedText = (text) => {
    const raw = String(text || '').replace(/\r\n/g, '\n');
    if (!raw) return;
    const r = currentRange();
    r.deleteContents();
    const frag = document.createDocumentFragment();
    appendParsed(frag, raw);
    const nodes = Array.from(frag.childNodes);
    r.insertNode(frag);
    editor.focus();
    if (nodes.length) setCaretAfter(nodes[nodes.length - 1]);
    emit();
  };
  const insertToken = (rawKey) => {
    const canonical = canonicalVarKey(rawKey);
    if (!canonical) return;
    const r = currentRange();
    r.deleteContents();
    const span = tokenSpan(canonical);
    r.insertNode(span);
    const zw = document.createTextNode('\u200b');
    span.after(zw);
    editor.focus();
    setCaretAfter(zw);
    emit();
  };
  const removeAdjacentToken = (direction) => {
    const sel = window.getSelection();
    if (!sel || !sel.rangeCount) return false;
    const r = sel.getRangeAt(0);
    if (!r.collapsed || !editor.contains(r.startContainer)) return false;
    const sc = r.startContainer;
    const so = r.startOffset;
    let cand = null;
    if (sc.nodeType === Node.TEXT_NODE) {
      if (direction === 'back' && so === 0) {
        let sib = sc.previousSibling;
        while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.previousSibling;
        if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
      } else if (direction === 'fwd' && so === (sc.nodeValue || '').length) {
        let sib = sc.nextSibling;
        while (sib && sib.nodeType === Node.TEXT_NODE && !(sib.nodeValue || '').replace(/\u200b/g, '')) sib = sib.nextSibling;
        if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
      }
    } else if (sc === editor) {
      const idx = direction === 'back' ? so - 1 : so;
      const sib = editor.childNodes[idx];
      if (sib && sib.nodeType === Node.ELEMENT_NODE && sib.classList.contains('bot-token')) cand = sib;
    }
    if (!cand) return false;
    const next = cand.nextSibling;
    if (next && next.nodeType === Node.TEXT_NODE && !(next.nodeValue || '').replace(/\u200b/g, '')) next.remove();
    const marker = document.createTextNode('\u200b');
    cand.replaceWith(marker);
    setCaretAfter(marker);
    emit();
    return true;
  };
  const setValue = (v) => {
    editor.replaceChildren();
    appendParsed(editor, v == null ? '' : String(v));
    syncEmpty();
    savedRange = null;
  };

  editor.addEventListener('keydown', (e) => {
    if (e.isComposing || composing) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      insertText('\n');
    } else if (e.key === 'Backspace') {
      if (removeAdjacentToken('back')) e.preventDefault();
    } else if (e.key === 'Delete') {
      if (removeAdjacentToken('fwd')) e.preventDefault();
    }
  });
  editor.addEventListener('paste', (e) => {
    e.preventDefault();
    const text = ((e.clipboardData || window.clipboardData) && (e.clipboardData || window.clipboardData).getData('text/plain')) || '';
    if (text) insertParsedText(text);
  });
  editor.addEventListener('compositionstart', () => { composing = true; });
  editor.addEventListener('compositionend', () => { composing = false; saveSelection(); emit(); });
  editor.addEventListener('input', () => { if (composing) return; saveSelection(); emit(); });
  editor.addEventListener('keyup', saveSelection);
  editor.addEventListener('mouseup', saveSelection);
  editor.addEventListener('focus', saveSelection);
  editor.addEventListener('blur', () => { saveSelection(); if (onBlur) onBlur(serialize()); });
  editor.addEventListener('drop', (e) => e.preventDefault());

  setValue(value);

  const decorateAll = () => editor.querySelectorAll('.bot-token').forEach((span) => decorateToken(span));
  const setVarValues = (values) => {
    if (!values) return;
    for (const [k, v] of Object.entries(values)) varValues[canonicalVarKey(k)] = String(v == null ? '' : v);
    decorateAll();
  };

  const api = {
    wrap,
    el: editor,
    setValue,
    getValue: serialize,
    insertToken,
    setVarValues,
    refreshValues: () => { varValues = collectVarValues(templateKey, extraVars, preview); decorateAll(); },
    focus: () => editor.focus(),
    setPlaceholder: (text) => editor.setAttribute('data-placeholder', text || ''),
  };
  liveEditors.add(api);
  syncEmpty();
  return api;
}

export function refreshTokenEditors() {
  for (const ed of [...liveEditors]) {
    if (!ed.el.isConnected) { liveEditors.delete(ed); continue; }
    try { ed.refreshValues(); } catch (_) { /* ignore */ }
  }
}

export function createVarBar(editor, templateKey, dynamicKeys = null, options = {}) {
  const defs = varSpecsForTemplate(templateKey, dynamicKeys);
  const vals = collectVarValues(templateKey);
  const closers = [];
  const closeAll = () => closers.forEach((fn) => fn());

  const configChips = defs.config.map((v) => {
    const key = canonicalVarKey(v.key);
    const value = String(vals[key] || '').trim();
    const label = value || `{${key}}`;
    return h('button', {
      type: 'button', class: `bot-var-chip ${v.css_class || 'var-config'}`,
      title: `插入变量 {${key}}（${v.label || key}）${v.description ? ' · ' + v.description : ''}${value ? ' · 当前内容：' + value : ' · 未配置，显示变量名'}`,
      text: label.length > 20 ? label.slice(0, 20) + '…' : label,
      onmousedown: (e) => e.preventDefault(),
      onclick: () => editor.insertToken(key),
    });
  });

  const makePicker = ({ triggerClass, triggerText, triggerTitle, ariaLabel, items, itemClass, onPick }) => {
    let open = false;
    let pop = null;
    let trigger = null;
    const close = () => {
      if (!open) return;
      open = false;
      if (pop) pop.hidden = true;
      if (trigger) trigger.setAttribute('aria-expanded', 'false');
      document.removeEventListener('mousedown', onDocClick, true);
      document.removeEventListener('keydown', onDocEsc, true);
    };
    const onDocClick = (e) => { if (pop && !pop.contains(e.target) && e.target !== trigger) close(); };
    const onDocEsc = (e) => { if (e.key === 'Escape') close(); };
    const openPop = () => {
      if (!pop) return;
      closeAll();
      open = true;
      pop.hidden = false;
      if (trigger) trigger.setAttribute('aria-expanded', 'true');
      setTimeout(() => {
        document.addEventListener('mousedown', onDocClick, true);
        document.addEventListener('keydown', onDocEsc, true);
      }, 0);
    };
    closers.push(close);
    trigger = h('button', {
      type: 'button', class: `bot-var-chip ${triggerClass}`, text: triggerText, title: triggerTitle,
      'aria-haspopup': 'listbox', 'aria-expanded': 'false',
      onmousedown: (e) => e.preventDefault(),
      onclick: (e) => { e.stopPropagation(); if (open) close(); else openPop(); },
    });
    pop = h('div', { class: 'bot-dyn-pop', role: 'listbox', 'aria-label': ariaLabel, hidden: true },
      items.map((v) => h('button', {
        type: 'button', class: `bot-dyn-item${itemClass ? ' ' + itemClass : ''}`, role: 'option', title: v.description || '',
        onmousedown: (e) => e.preventDefault(),
        onclick: () => { onPick(v); close(); },
      },
        h('span', { class: 'bot-token var-dynamic bot-dyn-token', text: canonicalVarKey(v.key) }),
        h('span', { class: 'bot-dyn-desc', text: v.description || v.label || '' }))));
    return { trigger, pop };
  };

  let dynTrigger = null;
  let dynPop = null;
  let dataTrigger = null;
  let dataPop = null;
  if (defs.dynamic.length) {
    const picker = makePicker({
      triggerClass: 'bot-dyn-trigger', triggerText: '＋ 动态变量',
      triggerTitle: '把动态变量插入页面正文（由实时数据填充，不可编辑）',
      ariaLabel: '动态变量列表', items: defs.dynamic, itemClass: '',
      onPick: (v) => editor.insertToken(canonicalVarKey(v.key)),
    });
    dynTrigger = picker.trigger; dynPop = picker.pop;
    if (typeof options.onAddDataSource === 'function') {
      const dataPicker = makePicker({
        triggerClass: 'bot-dyn-data-trigger', triggerText: '＋ 数据源',
        triggerTitle: '仅添加为按钮数据源，不显示在页面正文',
        ariaLabel: '按钮数据源列表', items: defs.dynamic, itemClass: 'bot-dyn-data-item',
        onPick: (v) => options.onAddDataSource(canonicalVarKey(v.key)),
      });
      dataTrigger = dataPicker.trigger; dataPop = dataPicker.pop;
    }
  }

  return h('div', { class: 'bot-var-bar' },
    h('div', { class: 'bot-var-chips' }, ...configChips, dynTrigger, dataTrigger),
    dynPop, dataPop);
}
