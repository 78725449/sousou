// 唯一拖动排序手势实现：手机按钮、左侧树节点、右侧按钮标签共用。
let activeCleanup = null;

function clearDropClasses() {
  document.querySelectorAll('.is-drop-before, .is-drop-after').forEach((el) => {
    el.classList.remove('is-drop-before', 'is-drop-after');
  });
}

export function attachReorderGesture(el, opts = {}) {
  if (!el || !opts.key || !opts.pageKey) return;
  const { key, pageKey, orientation = 'vertical', holdMs = 0, ignoreSelector = '.kb-drill', onDrop } = opts;
  el.dataset.reorderKey = key;
  el.dataset.reorderPage = pageKey;
  el.dataset.reorderAxis = orientation;

  let pending = false;
  let active = false;
  let timer = null;
  let startX = 0;
  let startY = 0;
  let targetEl = null;
  let placement = 'after';

  const removeWindowListeners = () => {
    window.removeEventListener('pointermove', onMove, true);
    window.removeEventListener('pointerup', onUp, true);
    window.removeEventListener('pointercancel', onCancel, true);
  };

  const cleanup = () => {
    if (timer) { clearTimeout(timer); timer = null; }
    pending = false;
    active = false;
    removeWindowListeners();
    clearDropClasses();
    el.classList.remove('is-dragging');
    document.body.classList.remove('is-reordering');
    targetEl = null;
  };

  const beginDrag = () => {
    if (!pending || active) return;
    active = true;
    el.classList.add('is-dragging');
    document.body.classList.add('is-reordering');
  };

  const findDropTarget = (ev) => {
    const stack = typeof document.elementsFromPoint === 'function'
      ? document.elementsFromPoint(ev.clientX, ev.clientY)
      : [document.elementFromPoint(ev.clientX, ev.clientY)].filter(Boolean);
    for (const node of stack) {
      const elAt = node?.closest?.('[data-reorder-key]');
      if (!elAt) continue;
      if (elAt === el || elAt.dataset.reorderKey === key) continue;
      if (elAt.dataset.reorderPage !== pageKey) continue;
      return elAt;
    }
    return null;
  };

  const updateTarget = (ev) => {
    const next = findDropTarget(ev);
    if (next !== targetEl) {
      if (targetEl) targetEl.classList.remove('is-drop-before', 'is-drop-after');
      targetEl = next;
    }
    if (!targetEl) { placement = 'after'; return; }
    const rect = targetEl.getBoundingClientRect();
    const axis = targetEl.dataset.reorderAxis || orientation;
    placement = axis === 'horizontal'
      ? (ev.clientX >= rect.left + rect.width / 2 ? 'after' : 'before')
      : (ev.clientY >= rect.top + rect.height / 2 ? 'after' : 'before');
    targetEl.classList.toggle('is-drop-before', placement === 'before');
    targetEl.classList.toggle('is-drop-after', placement === 'after');
  };

  const suppressClick = () => {
    const kill = (e) => { e.preventDefault(); e.stopImmediatePropagation(); };
    window.addEventListener('click', kill, true);
    setTimeout(() => window.removeEventListener('click', kill, true), 0);
  };

  function onMove(ev) {
    if (!pending) return;
    const dist = Math.hypot(ev.clientX - startX, ev.clientY - startY);
    if (!active) {
      if (dist < (holdMs > 0 ? 10 : 4)) return;
      if (holdMs > 0) { cleanup(); return; }
      beginDrag();
    }
    if (!active) return;
    if (ev.cancelable) ev.preventDefault();
    updateTarget(ev);
  }

  function onUp() {
    if (!pending) return;
    const wasActive = active;
    const dropKey = targetEl?.dataset.reorderKey || '';
    const dropPlacement = placement;
    cleanup();
    if (wasActive) {
      suppressClick();
      if (dropKey && dropKey !== key) onDrop?.(key, dropKey, dropPlacement);
    }
  }

  function onCancel() { cleanup(); }

  const onDown = (ev) => {
    if (ev.pointerType === 'mouse' && ev.button !== 0) return;
    if (ignoreSelector && ev.target.closest?.(ignoreSelector)) return;
    if (activeCleanup) activeCleanup();
    pending = true;
    active = false;
    startX = ev.clientX;
    startY = ev.clientY;
    activeCleanup = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onCancel, true);
    if (holdMs > 0) timer = setTimeout(beginDrag, holdMs);
  };

  el.addEventListener('pointerdown', onDown);
}