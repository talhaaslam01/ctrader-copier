/**
 * Whether a right-click keeps the browser's menu: in text fields
 * (cut, copy, paste) and on selected text (copy). Elsewhere it only offers
 * browser actions such as Reload and Print.
 */
export function keepsContextMenu({ target, clientX: x, clientY: y }: MouseEvent): boolean {
  if (!(target instanceof Element)) return false;
  // Drop-downs are read-only inputs: nothing to paste there.
  const field = target.closest('input, textarea');
  if (field) return field.matches(':is(textarea, input:not([type]), [type="text"], [type="password"], [type="search"], [type="number"], [type="url"], [type="email"]):not([readonly], :disabled)');
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed) return false;
  return [...selection.getRangeAt(0).getClientRects()].some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom);
}
