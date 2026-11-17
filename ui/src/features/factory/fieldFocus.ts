/** Validation paths connect summaries to controls, without placing draft names in fragment URLs. */
export function factoryFieldId(field: string) {
  return `factory-field-${encodeURIComponent(field)}`;
}
export function focusFactoryField(requestedField: string) {
  const field = /^\/(?:entry|input_schema|execution|nodes|terminals)(?:\/|$)/u.test(requestedField)
    ? `/root${requestedField}`
    : requestedField;
  const exact = document.getElementById(factoryFieldId(field));
  if (exact) {
    revealAndFocus(exact);
    return;
  }
  const node = /^\/root\/nodes\/(\d+)(?:\/|$)/u.exec(field);
  if (node) {
    // Focus selects the step without treating validation navigation as a new
    // connection target in the graph's route-building mode.
    document.querySelector<HTMLButtonElement>(`[data-factory-node-index="${node[1]}"]`)?.focus();
  } else if (
    /^\/(?:limits|root\/(?:entry|input_schema|execution|terminals))(?:\/|$)/u.test(field)
  ) {
    const settings = document.querySelector<HTMLButtonElement>('[data-factory-settings]');
    if (settings?.getAttribute('aria-expanded') === 'false') settings.click();
  }
  queueMicrotask(() => {
    const exact = document.getElementById(factoryFieldId(field));
    if (exact) {
      revealAndFocus(exact);
      return;
    }
    const sections = [...document.querySelectorAll<HTMLElement>('[data-factory-field]')]
      .filter((element) => {
        const prefix = element.dataset.factoryField ?? '';
        return field === prefix || field.startsWith(`${prefix}/`);
      })
      .sort(
        (a, b) => (b.dataset.factoryField?.length ?? 0) - (a.dataset.factoryField?.length ?? 0),
      );
    if (sections[0]) revealAndFocus(sections[0]);
  });
}

function revealAndFocus(element: HTMLElement) {
  for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement)
    if (ancestor instanceof HTMLDetailsElement) ancestor.open = true;
  const budgetMode = element.matches(':disabled')
    ? element.closest('[data-factory-budget]')?.querySelector<HTMLElement>('[role="combobox"]')
    : null;
  (budgetMode ?? element).focus();
}
