import type { components } from '../../../.generated/api/schema';
import { FACTORY_AUTHORING_SCHEMAS } from '../../../.generated/api/factory-authoring';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { SelectMenu } from '../../shared/SelectMenu';
import { issueFieldLabel, type IssueFieldChoice } from './IssueFieldContracts';
import { useState } from 'react';
import { IssueAdmissionFilters } from './IssueAdmissionFilters';

type S = components['schemas'];
export type IssueAdmissionPolicy = S['FactoryFlowIssueAdmissionPolicy'];
export type AdmissionField = { alias: string; field: IssueFieldChoice; required: boolean };
const scheduling = FACTORY_AUTHORING_SCHEMAS.FactoryWorkClassification.properties;
const riskValues = scheduling.risk.enum;

function choices(field: AdmissionField) {
  return field.field.shape.type === 'enum'
    ? field.field.shape.values.filter((value): value is string => typeof value === 'string')
    : [];
}
function eligible(field: AdmissionField) {
  return field.required && choices(field).length > 0;
}

// Catalog order defines queue order. Risk is inferred only from exact platform
// level IDs and a unique eligible field, never a property name or display label.
export function defaultIssueAdmission(fields: readonly AdmissionField[]): IssueAdmissionPolicy {
  const available = fields.filter(eligible);
  const priority = available.find(({ field }) => field.source.kind === 'priority');
  const risks = available.filter(
    (field) =>
      field !== priority && choices(field).every((id) => riskValues.some((risk) => risk === id)),
  );
  const risk = risks.length === 1 ? risks[0] : undefined;
  return {
    priority: {
      field: priority?.alias ?? '',
      values: priority ? defaultPriorityValues(priority) : {},
    },
    risk: { field: risk?.alias ?? '', values: risk ? defaultRiskValues(risk) : {} },
    allowed: {},
  };
}

function defaultPriorityValues(field: AdmissionField) {
  return Object.fromEntries(
    choices(field).map((id, index, all) => [
      id,
      Math.round(scheduling.priority.maximum * (1 - index / Math.max(1, all.length - 1))),
    ]),
  );
}

function defaultRiskValues(field: AdmissionField) {
  return Object.fromEntries(
    choices(field).map((id) => [id, riskValues.find((risk) => risk === id) ?? 'critical']),
  );
}

/** Validate against the selected published fields; never infer admission from display labels. */
export function validIssueAdmission(
  policy: IssueAdmissionPolicy | undefined,
  fields: readonly AdmissionField[],
) {
  if (!policy) return true;
  const mapped = (field: string, values: Record<string, unknown>) => {
    const selected = fields.find((entry) => entry.alias === field && eligible(entry));
    return (
      selected &&
      Object.keys(values).length > 0 &&
      Object.keys(values).every((value) => choices(selected).includes(value))
    );
  };
  return (
    fields.some(
      ({ alias, field, required }) =>
        alias === policy.priority.field && field.source.kind === 'priority' && required,
    ) &&
    mapped(policy.priority.field, policy.priority.values) &&
    Object.values(policy.priority.values).every(
      (value) =>
        Number.isSafeInteger(value) &&
        value >= scheduling.priority.minimum &&
        value <= scheduling.priority.maximum,
    ) &&
    mapped(policy.risk.field, policy.risk.values) &&
    Object.values(policy.risk.values).every((value) => riskValues.includes(value)) &&
    Object.entries(policy.allowed ?? {}).every(([alias, values]) =>
      mapped(alias, Object.fromEntries(values.map((value) => [value, true]))),
    )
  );
}

/** Shared admission controls for the generic snapshot editor and versioned examples. */
export function IssueAdmission({
  value,
  fields,
  onChange,
}: {
  value: IssueAdmissionPolicy | undefined;
  fields: readonly AdmissionField[];
  onChange: (value: IssueAdmissionPolicy | undefined) => void;
}) {
  const { t } = usePresentation();
  const [advanced, setAdvanced] = useState(false);
  const available = fields.filter(eligible);
  const options = (entries: readonly AdmissionField[]) => [
    { value: '', label: t('factory.chooseInput') },
    ...entries.map(({ alias, field }) => ({
      value: alias,
      label: `${issueFieldLabel(field, t)} · ${alias}`,
    })),
  ];
  return (
    <fieldset>
      <legend>{t('factory.snapshotAdmission')}</legend>
      <p>{t('factory.snapshotAdmissionHelp')}</p>
      <label>
        <input
          type="checkbox"
          checked={!!value}
          onChange={(event) =>
            onChange(event.target.checked ? defaultIssueAdmission(fields) : undefined)
          }
        />
        {t('factory.enableSnapshotAdmission')}
      </label>
      {value ? (
        <>
          <p>{t('factory.admissionPriorityHelp')}</p>
          <p>{t('factory.admissionPriorityField')}</p>
          <SelectMenu
            ariaLabel={t('factory.admissionPriorityField')}
            value={value.priority.field}
            options={options(available.filter(({ field }) => field.source.kind === 'priority'))}
            onValueChange={(alias) => {
              if (alias === value.priority.field) return;
              const field = available.find((item) => item.alias === alias);
              onChange({
                ...value,
                priority: { field: alias, values: field ? defaultPriorityValues(field) : {} },
              });
            }}
          />
          <p>{t('factory.admissionRiskHelp')}</p>
          <p>{t('factory.admissionRiskField')}</p>
          <SelectMenu
            ariaLabel={t('factory.admissionRiskField')}
            value={value.risk.field}
            options={options(available)}
            onValueChange={(alias) => {
              if (alias === value.risk.field) return;
              const field = available.find((item) => item.alias === alias);
              onChange({
                ...value,
                risk: { field: alias, values: field ? defaultRiskValues(field) : {} },
              });
            }}
          />
          {available
            .filter(({ alias }) => alias === value.risk.field)
            .flatMap((field) =>
              choices(field).map((choice) => {
                const risk = value.risk.values[choice];
                return (
                  <p key={choice}>
                    {t('factory.admissionRiskSummary', {
                      choice: field.field.choice_labels?.[choice] ?? choice,
                      risk: risk ? t(`triageResult.value.${risk}`) : t('factory.chooseInput'),
                    })}
                  </p>
                );
              }),
            )}
          <details onToggle={(event) => setAdvanced(event.currentTarget.open)}>
            <summary>{t('factory.admissionAdvanced')}</summary>
            {advanced ? (
              <>
                {available
                  .filter(({ alias }) => alias === value.priority.field)
                  .flatMap((field) =>
                    choices(field).map((choice) => (
                      <label key={choice}>
                        {t('factory.schedulingPriority', { choice })}
                        <input
                          type="number"
                          min={scheduling.priority.minimum}
                          max={scheduling.priority.maximum}
                          value={value.priority.values[choice] ?? ''}
                          onChange={(event) => {
                            const values = { ...value.priority.values };
                            if (event.target.value === '') delete values[choice];
                            else values[choice] = Number(event.target.value);
                            onChange({ ...value, priority: { ...value.priority, values } });
                          }}
                        />
                      </label>
                    )),
                  )}
                {available
                  .filter(({ alias }) => alias === value.risk.field)
                  .flatMap((field) =>
                    choices(field).map((choice) => (
                      <div key={choice}>
                        <p>{t('factory.admissionRisk', { choice })}</p>
                        <SelectMenu
                          ariaLabel={t('factory.admissionRisk', { choice })}
                          value={value.risk.values[choice] ?? ''}
                          options={[
                            { value: '', label: t('factory.chooseInput') },
                            ...riskValues.map((risk) => ({
                              value: risk,
                              label: t(`triageResult.value.${risk}`),
                            })),
                          ]}
                          onValueChange={(risk) => {
                            const values = { ...value.risk.values };
                            const supported = riskValues.find((entry) => entry === risk);
                            if (supported) values[choice] = supported;
                            else delete values[choice];
                            onChange({ ...value, risk: { ...value.risk, values } });
                          }}
                        />
                      </div>
                    )),
                  )}
              </>
            ) : null}
          </details>
          <IssueAdmissionFilters
            fields={available}
            value={value.allowed ?? {}}
            onChange={(allowed) => onChange({ ...value, allowed })}
          />
          {!validIssueAdmission(value, fields) ? (
            <p role="alert">{t('factory.admissionInvalid')}</p>
          ) : null}
        </>
      ) : null}
    </fieldset>
  );
}
