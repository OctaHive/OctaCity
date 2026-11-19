import { useEffect, useRef, type RefObject } from 'react';

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not(:disabled)',
  'summary',
  'input:not(:disabled)',
  'select:not(:disabled)',
  'textarea:not(:disabled)',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

interface OverlayFocusOptions {
  active?: boolean;
  containerRef: RefObject<HTMLElement | null>;
  initialFocusRef: RefObject<HTMLElement | null>;
  onDismiss: () => void;
  priority?: boolean;
  restoreFocus: () => void;
}

/** Contains keyboard focus in an open overlay and restores it when the overlay closes. */
export function useOverlayFocus({
  active = true,
  containerRef,
  initialFocusRef,
  onDismiss,
  priority = false,
  restoreFocus,
}: OverlayFocusOptions): void {
  const onDismissRef = useRef(onDismiss);
  const restoreFocusRef = useRef(restoreFocus);
  onDismissRef.current = onDismiss;
  restoreFocusRef.current = restoreFocus;

  useEffect(() => {
    if (!active) {
      return;
    }
    const container = containerRef.current;
    if (container === null) {
      return;
    }

    // Mounted drafts may be hidden while another settings view is active.
    const hidden = () => container.closest('[hidden], [inert]') !== null;
    if (!hidden()) initialFocusRef.current?.focus();

    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (hidden()) return;
      if (priority && (event.key === 'Escape' || event.key === 'Tab')) {
        event.stopPropagation();
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        onDismissRef.current();
        return;
      }
      if (event.key !== 'Tab') {
        return;
      }

      const focusable = [...container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)].filter(
        (element) => {
          if (element.matches(':disabled') || element.closest('[hidden], [inert]')) return false;
          const closed = element.closest('details:not([open])');
          return !closed || closed.querySelector(':scope > summary')?.contains(element);
        },
      );
      if (focusable.length === 0) {
        event.preventDefault();
        container.focus();
        return;
      }

      const first = focusable[0];
      const last = focusable.at(-1);
      const active = document.activeElement;
      const activeIsFocusable = active instanceof HTMLElement && focusable.includes(active);
      if (event.shiftKey && (active === first || !activeIsFocusable)) {
        event.preventDefault();
        last?.focus();
      } else if (!event.shiftKey && (active === last || !activeIsFocusable)) {
        event.preventDefault();
        first?.focus();
      }
    };

    if (priority) {
      globalThis.addEventListener('keydown', handleKeyDown, true);
    } else {
      document.addEventListener('keydown', handleKeyDown, true);
    }
    return () => {
      if (priority) {
        globalThis.removeEventListener('keydown', handleKeyDown, true);
      } else {
        document.removeEventListener('keydown', handleKeyDown, true);
      }
      restoreFocusRef.current();
    };
  }, [active, containerRef, initialFocusRef, priority]);
}
