import { useState } from 'react';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { SelectMenu } from '../../shared/SelectMenu';
import { issueFieldLabel } from './IssueFieldContracts';
import type { AdmissionField, IssueAdmissionPolicy } from './IssueAdmission';

/** Only explicit filters are stored: removing their last value restores unrestricted admission. */
export function IssueAdmissionFilters({
  fields,
  value,
  onChange,
}: {
  fields: readonly AdmissionField[];
  value: NonNullable<IssueAdmissionPolicy['allowed']>;
  onChange: (value: NonNullable<IssueAdmissionPolicy['allowed']>) => void;
}) {
  const { t } = usePresentation();
  const [selected, setSelected] = useState('');
  const field = fields.find(({ alias }) => alias === selected) ?? fields[0];
  const choices = field?.field.shape.type === 'enum' ? field.field.shape.values : [];
  const label = (alias: string) => {
    const field = fields.find((field) => field.alias === alias);
    return field ? issueFieldLabel(field.field, t) : alias;
  };
  return (
    <fieldset>
      <legend>{t('factory.admissionFilters')}</legend>
      {!Object.keys(value).length ? <p>{t('factory.admissionUnrestricted')}</p> : null}
      {Object.entries(value).map(([alias, values]) => (
        <fieldset key={alias}>
          <legend>{label(alias)}</legend>
          <p>{t('factory.admissionFilterHelp')}</p>
          <ul>
            {values.map((choice) => (
              <li key={choice}>
                {fields.find((field) => field.alias === alias)?.field.choice_labels?.[choice] ??
                  choice}{' '}
                <button
                  type="button"
                  aria-label={t('factory.admissionRemoveValue', { field: alias, choice })}
                  onClick={() => {
                    const allowed = { ...value };
                    const remaining = values.filter((id) => id !== choice);
                    if (remaining.length) allowed[alias] = remaining;
                    else delete allowed[alias];
                    onChange(allowed);
                  }}
                >
                  {t('factory.removeItem')}
                </button>
              </li>
            ))}
          </ul>
        </fieldset>
      ))}
      {field ? (
        <>
          <p>{t('factory.admissionFilterField')}</p>
          <SelectMenu
            ariaLabel={t('factory.admissionFilterField')}
            value={field.alias}
            options={fields.map(({ alias }) => ({ value: alias, label: label(alias) }))}
            onValueChange={setSelected}
          />
          <p>{t('factory.admissionAddValue')}</p>
          <SelectMenu
            ariaLabel={t('factory.admissionAddValue')}
            value=""
            options={[
              { value: '', label: t('factory.chooseInput') },
              ...choices
                .filter(
                  (choice): choice is string =>
                    typeof choice === 'string' && !value[field.alias]?.includes(choice),
                )
                .map((choice) => ({
                  value: choice,
                  label: field.field.choice_labels?.[choice] ?? choice,
                })),
            ]}
            onValueChange={(choice) => {
              if (choice)
                onChange({ ...value, [field.alias]: [...(value[field.alias] ?? []), choice] });
            }}
          />
        </>
      ) : null}
    </fieldset>
  );
}
