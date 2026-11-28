import { Link } from 'react-router-dom';
import type { components } from '../../.generated/api/schema';
import { usePresentation } from '../app/presentation/PresentationProvider';
import styles from './FactoryRead.module.css';

type Run = Pick<
  components['schemas']['FactoryRunSummaryResource'],
  'project_id' | 'configuration_id'
>;
type Context = components['schemas']['FactoryExecutionFailureContext'];
const resourceLabels = {
  cpu_millis: 'factory.resourceCpuAllocation',
  memory_bytes: 'factory.resourceMemory',
  disk_bytes: 'factory.resourceDisk',
  process_count: 'factory.resourceProcesses',
  elapsed_millis: 'factory.resourceElapsed',
  max_descendants: 'factory.resourceDescendants',
  artifact_count: 'factory.resourceArtifactCount',
  artifact_bytes: 'factory.resourceArtifactBytes',
  report_count: 'factory.resourceReportCount',
  report_bytes: 'factory.resourceReportBytes',
} as const;

/** Displays frozen allocations or a retained pre-Build capacity refusal, never measured usage. */
export function FactoryExecutionFailureDetails({ run, context }: { run: Run; context: Context }) {
  const { t } = usePresentation();
  const comparison = context.limits.some((limit) => limit.requested !== limit.effective);
  const configuration = new URLSearchParams({
    project_id: run.project_id,
    configuration_id: run.configuration_id,
    edit_configuration: run.configuration_id,
    focus_field: '/permission_ceiling',
  });
  const flowField = (field: string) =>
    `/factory?${new URLSearchParams({
      project_id: run.project_id,
      flow_definition_id: context.definition.id,
      flow_version: String(context.definition.version),
      edit_flow: context.definition.id,
      focus_field: field,
    })}`;
  return (
    <>
      {context.build_id ? (
        <Link to={`/builds/${encodeURIComponent(context.build_id)}`}>
          {t('factory.openExecutionBuild')}
        </Link>
      ) : null}
      {context.limits.length ? (
        <>
          <p>{t('factory.allocationEvidence')}</p>
          <div className={styles.limitTable}>
            <table aria-label={t('factory.executionResourceLimits')}>
              <thead>
                <tr>
                  <th scope="col">{t('factory.resource')}</th>
                  <th scope="col">{t(comparison ? 'factory.requestedLimit' : 'factory.limit')}</th>
                  {comparison ? <th scope="col">{t('factory.limit')}</th> : null}
                  <th scope="col">{t('factory.limitingSetting')}</th>
                </tr>
              </thead>
              <tbody>
                {context.limits.map((limit) => (
                  <tr key={limit.resource}>
                    <th scope="row">{t(resourceLabels[limit.resource])}</th>
                    <td colSpan={comparison && limit.requested === limit.effective ? 2 : 1}>
                      {limit.requested}
                    </td>
                    {comparison && limit.requested !== limit.effective ? (
                      <td>
                        {t(
                          limit.sources.some((source) => source.kind === 'build_configuration')
                            ? 'factory.availableLimit'
                            : 'factory.allowedLimit',
                        )}
                        : {limit.effective}
                      </td>
                    ) : null}
                    <td>
                      {limit.sources.length ? (
                        <ul>
                          {limit.sources.map((source) => (
                            <li key={source.kind}>
                              {source.kind === 'access_profile' ? (
                                <>
                                  {source.name} · v{source.reference.version}{' '}
                                  <Link to={`/factory?${configuration}`}>
                                    {t('factory.reviewAccessProfile')}
                                  </Link>
                                </>
                              ) : (
                                <>
                                  <span>
                                    {source.name} · v{source.reference.version}
                                  </span>{' '}
                                  {source.kind === 'build_configuration' ? (
                                    <>
                                      <code>{source.reference.id}</code>
                                      <p>
                                        {t('factory.buildLimitConflictAction', {
                                          required: limit.requested,
                                        })}
                                      </p>
                                    </>
                                  ) : null}
                                  <Link to={flowField(`/root/nodes/${context.node_index}/build`)}>
                                    {t('factory.reviewStepExecutor')}
                                  </Link>
                                </>
                              )}
                            </li>
                          ))}
                        </ul>
                      ) : (
                        '—'
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      ) : (
        <p>{t('factory.historicalLimitsUnavailable')}</p>
      )}
    </>
  );
}
