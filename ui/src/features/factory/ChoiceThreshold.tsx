import { useState } from 'react';
import type { components } from '../../../.generated/api/schema';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { SelectMenu } from '../../shared/SelectMenu';

type S = components['schemas'];
type Predicate = S['FactoryFlowPredicate'];
type Choice = { path: string; label: string; values: string[] };
function choiceFields(shape: S['FactoryFlowValueSchema'], parts: string[] = []): Choice[] {
  if (shape.type === 'object')
    return Object.entries(shape.fields).flatMap(([name, field]) =>
      choiceFields(field.value, [...parts, name]),
    );
  if (shape.type !== 'enum' || !shape.values.every((value) => typeof value === 'string')) return [];
  return [
    {
      path: parts.map((part) => `/${part.replaceAll('~', '~0').replaceAll('/', '~1')}`).join(''),
      label: parts.join(' › '),
      values: shape.values.filter((value): value is string => typeof value === 'string'),
    },
  ];
}
function choiceComparison(value: Predicate | undefined) {
  if (
    value?.operation === 'compare' &&
    value.comparison === 'equal' &&
    value.left.source === 'path'
  )
    return { path: value.left.path, operand: value.right };
}
function readThreshold(value: Predicate) {
  if (value.operation === 'for_each') {
    const test = choiceComparison(value.predicate);
    if (
      value.quantifier === 'any' &&
      value.collection.source === 'literal' &&
      Array.isArray(value.collection.value) &&
      test?.operand.source === 'item' &&
      test.operand.path === ''
    )
      return { path: test.path, choices: value.collection.value };
    return;
  }
  const tests = (value.operation === 'any' ? value.predicates : [value]).map(choiceComparison);
  const first = tests[0];
  if (
    first &&
    tests.every((test) => test?.path === first.path && test.operand.source === 'literal')
  )
    return {
      path: first.path,
      choices: tests.map((test) =>
        test?.operand.source === 'literal' ? test.operand.value : null,
      ),
    };
}

/** Compile an inclusive ordered choice range into the ordinary editable predicate grammar. */
export function ChoiceThreshold({
  shape,
  value,
  condition,
  onChange,
}: {
  shape: S['FactoryFlowValueSchema'];
  value: Predicate;
  condition: string;
  onChange: (value: Predicate) => void;
}) {
  const { t } = usePresentation();
  const [path, setPath] = useState<string | null>(null);
  const fields = choiceFields(shape);
  const saved = readThreshold(value);
  const selected = fields.find((field) => field.path === (path ?? saved?.path));
  const start =
    selected && saved?.path === selected.path ? selected.values.length - saved.choices.length : -1;
  const threshold =
    start >= 0 &&
    selected &&
    saved &&
    selected.values.slice(start).every((choice, index) => choice === saved.choices[index])
      ? selected.values[start]
      : undefined;
  if (!fields.length) return null;
  return (
    <>
      <SelectMenu
        ariaLabel={t('factory.choiceField')}
        value={selected?.path ?? ''}
        options={[
          { value: '', label: t('factory.chooseInput') },
          ...fields.map((field) => ({ value: field.path, label: field.label })),
        ]}
        onValueChange={setPath}
      />
      {selected ? (
        <SelectMenu
          ariaLabel={t('factory.choiceThreshold', { field: selected.label, condition })}
          value={threshold ?? ''}
          options={[
            { value: '', label: t('factory.chooseInput') },
            ...selected.values.map((value) => ({ value, label: value })),
          ]}
          onValueChange={(value) => {
            const start = selected.values.indexOf(value);
            if (start >= 0)
              onChange({
                operation: 'for_each',
                quantifier: 'any',
                collection: { source: 'literal', value: selected.values.slice(start) },
                predicate: {
                  operation: 'compare',
                  comparison: 'equal',
                  left: { source: 'path', path: selected.path },
                  right: { source: 'item', path: '' },
                },
              });
          }}
        />
      ) : null}
      <p>{t('factory.choiceThresholdHelp')}</p>
    </>
  );
}
