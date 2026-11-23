import { profileTimeRequirement } from './flowRequirements';
import { useEffect, useId, useRef, useState } from 'react';
import { usePresentation } from '../../app/presentation/PresentationProvider';
import { useOverlayFocus } from '../../shared/useOverlayFocus';
import { QueryFailureNotice } from '../../shared/QueryStateNotice';
import { SelectMenu } from '../../shared/SelectMenu';
import type { FlowAuthoringServices } from './FlowPrimitives';
import type { RoleServices } from './StageProfiles';
import { ProfileCandidatePicker } from './ProfileCandidatePicker';
import type { components } from '../../../.generated/api/schema';
import { flowSchemaChanges } from './flowSchemas';
import { DependencySchemaChanges, DependencyChanges, DependencyLimits } from './DependencyChanges';
import {
  dependencyGroups,
  groupKey,
  installedProfiles,
  prepareDependencies,
  targetContract,
  dependencyUseKey,
  targetLabel,
  type DependencyDraft,
  type DependencyGroup,
  type DependencyUpdate,
  type DependencyUse,
  type DependencyProblem,
} from './dependencyUpdates';
import styles from '../../shared/ConfirmedCommand.module.css';

type Review = {
  baseline: string;
  draft: DependencyDraft;
  groups: DependencyGroup[];
  selected: Record<string, number | undefined>;
  proposal: DependencyDraft | null;
  problems: DependencyProblem[];
  profiles: Record<string, components['schemas']['FactoryRoleProfile']>;
};
const updates = (review: Review): DependencyUpdate[] =>
  review.groups.flatMap((group) => {
    const target = group.targets[review.selected[groupKey(group)]!];
    return target ? [{ group, target }] : [];
  });

function dependencyLabel(use: DependencyUse) {
  const profile = use.profile;
  return [
    use.node,
    use.candidate &&
    use.candidate !== profile?.reference.id &&
    use.candidate !== profile?.definition.name
      ? use.candidate
      : null,
    profile ? `${profile.definition.name} · v${profile.reference.version}` : null,
  ]
    .filter(Boolean)
    .join(' · ');
}

/** Reads and reviews logical transitions; publication and execution remain separate actions. */
export function PipelineDependencies({
  value,
  services,
  roles,
  disabled,
  onChange,
}: {
  value: DependencyDraft;
  services: FlowAuthoringServices;
  roles?: RoleServices | undefined;
  disabled: boolean;
  onChange: (draft: DependencyDraft) => void;
}) {
  const { t } = usePresentation();
  const titleId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null),
    dialogRef = useRef<HTMLDivElement>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState(false),
    [error, setError] = useState<Error | null>(null),
    [installationChanged, setInstallationChanged] = useState(false);
  const requestRef = useRef<AbortController | null>(null),
    latestValueRef = useRef(value);
  latestValueRef.current = value;
  const latestReviewRef = useRef(review);
  latestReviewRef.current = review;
  useEffect(() => () => requestRef.current?.abort(), []);
  function begin() {
    requestRef.current?.abort();
    const controller = new AbortController();
    requestRef.current = controller;
    setBusy(true);
    setError(null);
    return controller;
  }
  function cancel() {
    requestRef.current?.abort();
    setReview(null);
    setBusy(false);
  }
  useOverlayFocus({
    active: !!review,
    containerRef: dialogRef,
    initialFocusRef: dialogRef,
    onDismiss: cancel,
    restoreFocus: () => triggerRef.current?.focus(),
  });
  async function discover(draft: DependencyDraft, signal: AbortSignal) {
    const [current, profiles] = await Promise.all([
      services.api.getAuthoringCapabilities(services.projectId, signal),
      installedProfiles(
        draft.root.nodes.some((node) => node.profile_selection) ? roles : undefined,
        signal,
      ),
    ]);
    return dependencyGroups(draft, current.commands, profiles);
  }
  async function prepare(next: Review, controller: AbortController) {
    const proposal = await prepareDependencies(
      next.draft,
      updates(next),
      roles,
      controller.signal,
      next.profiles,
    );
    if (!controller.signal.aborted)
      setReview({ ...next, proposal: proposal.draft, problems: proposal.problems });
  }
  async function open() {
    const controller = begin();
    setInstallationChanged(false);
    const captured: Review = {
      baseline: JSON.stringify(value),
      draft: structuredClone(value),
      groups: [],
      selected: {},
      proposal: null,
      problems: [],
      profiles: {},
    };
    setReview(captured);
    try {
      const groups = await discover(captured.draft, controller.signal);
      if (controller.signal.aborted) return;
      await prepare(
        {
          ...captured,
          groups,
          selected: Object.fromEntries(
            groups
              .filter((group) => group.targets.length === 1)
              .map((group) => [groupKey(group), 0]),
          ),
        },
        controller,
      );
    } catch (failure) {
      if (!controller.signal.aborted)
        setError(failure instanceof Error ? failure : new Error('Dependency discovery failed'));
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  async function choose(group: DependencyGroup, choice: string) {
    if (!review) return;
    const controller = begin();
    const next = {
      ...review,
      selected: {
        ...review.selected,
        [groupKey(group)]: choice === '' ? undefined : Number(choice),
      },
      proposal: null,
    };
    setReview(next);
    try {
      await prepare(next, controller);
    } catch (failure) {
      if (!controller.signal.aborted)
        setError(failure instanceof Error ? failure : new Error('Dependency discovery failed'));
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  async function chooseProfile(
    use: DependencyUse,
    profile: components['schemas']['FactoryRoleProfile'],
  ) {
    if (!review || review !== latestReviewRef.current || requestRef.current?.signal.aborted) return;
    const controller = begin();
    const next = {
      ...review,
      profiles: { ...review.profiles, [dependencyUseKey(use)]: profile },
      proposal: null,
    };
    setReview(next);
    try {
      await prepare(next, controller);
    } catch (failure) {
      if (!controller.signal.aborted)
        setError(failure instanceof Error ? failure : new Error('Dependency discovery failed'));
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  async function apply() {
    if (disabled || !review?.proposal || review.baseline !== JSON.stringify(latestValueRef.current))
      return;
    const controller = begin();
    try {
      const current = await discover(review.draft, controller.signal);
      if (controller.signal.aborted) return;
      if (JSON.stringify(current) !== JSON.stringify(review.groups)) {
        setInstallationChanged(true);
        return;
      }
      const checked = await prepareDependencies(
        review.draft,
        updates(review),
        roles,
        controller.signal,
        review.profiles,
      );
      if (controller.signal.aborted) return;
      if (
        checked.problems.length ||
        JSON.stringify(checked.draft) !== JSON.stringify(review.proposal)
      ) {
        setInstallationChanged(true);
        return;
      }
      if (review.baseline !== JSON.stringify(latestValueRef.current)) return;
      onChange(review.proposal);
      setReview(null);
    } catch (failure) {
      if (!controller.signal.aborted)
        setError(failure instanceof Error ? failure : new Error('Dependency discovery failed'));
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }
  const schemaChanges = review?.proposal
    ? flowSchemaChanges(review.draft.root, review.proposal.root)
    : [];
  const stale = review?.baseline !== JSON.stringify(value);
  return (
    <>
      {disabled ? <p>{t('factory.dependencyDraftPending')}</p> : null}
      <button
        type="button"
        ref={triggerRef}
        disabled={disabled || busy}
        onClick={() => void open()}
      >
        {t('factory.updateDependencies')}
      </button>
      {review ? (
        <div className={styles.layer}>
          <div
            className={styles.dialog}
            role="dialog"
            aria-modal="true"
            aria-labelledby={titleId}
            tabIndex={-1}
            ref={dialogRef}
          >
            <h2 id={titleId}>{t('factory.updateDependencies')}</h2>
            <p>{t('factory.dependencyReviewHelp')}</p>
            {busy ? <p role="status">{t('factory.loadingStepCapabilities')}</p> : null}
            {error ? (
              <QueryFailureNotice
                error={error}
                title={t('factory.updateDependencies')}
                onRetry={() => void open()}
              />
            ) : null}
            {review.groups.map((group) => {
              const selected = review.selected[groupKey(group)];
              const target = selected === undefined ? undefined : group.targets[selected];
              return (
                <section key={groupKey(group)}>
                  <h3>
                    {group.before.identity} · v{group.before.major}
                    {target ? ` → v${targetContract(target).major}` : ''}
                  </h3>
                  <ul>
                    {group.uses.map((use) => (
                      <li key={JSON.stringify([use.node, use.candidate])}>
                        {dependencyLabel(use)}
                      </li>
                    ))}
                  </ul>
                  {group.targets.length > 1 ? (
                    <>
                      <p>{t('factory.dependencyAmbiguous')}</p>
                      <SelectMenu
                        ariaLabel={t('factory.dependencyReplacement', {
                          name: group.before.identity,
                        })}
                        value={selected === undefined ? '' : String(selected)}
                        options={[
                          { value: '', label: t('factory.chooseInput') },
                          ...group.targets.map((target, index) => ({
                            value: String(index),
                            label: `${targetLabel(target)} · v${targetContract(target).major} · ${targetContract(target).digest.slice(0, 8)}`,
                          })),
                        ]}
                        onValueChange={(choice) => void choose(group, choice)}
                      />
                    </>
                  ) : null}
                  {target && review.proposal ? (
                    <DependencyChanges
                      before={review.draft}
                      after={review.proposal}
                      uses={group.uses}
                    />
                  ) : null}
                  {!group.targets.length ? (
                    <p role="alert">{t('factory.dependencyUnavailable')}</p>
                  ) : null}
                </section>
              );
            })}
            {review.proposal ? (
              <DependencySchemaChanges before={review.draft} after={review.proposal} />
            ) : null}
            {review.proposal && review.groups.length ? (
              <DependencyLimits before={review.draft} after={review.proposal} />
            ) : null}
            {review.problems.map((use) => {
              const update = updates(review).find(({ group }) =>
                group.uses.some((item) => dependencyUseKey(item) === dependencyUseKey(use)),
              );
              const original = update?.group.uses.find(
                (item) => dependencyUseKey(item) === dependencyUseKey(use),
              );
              const target = update?.target;
              return (
                <section key={dependencyUseKey(use)}>
                  <p role="alert">
                    {dependencyLabel(use)} ·{' '}
                    {t(
                      use.reason === 'duplicate_profile'
                        ? 'factory.profileAlreadyUsed'
                        : 'factory.executorProfileIncompatible',
                    )}
                  </p>
                  {roles && original?.profile && target?.kind === 'profile' ? (
                    <fieldset disabled={busy}>
                      <legend>
                        {t('factory.dependencyProfileChoice', {
                          name: dependencyLabel(use),
                        })}
                      </legend>
                      <p>{t('factory.dependencyProfileHelp')}</p>
                      <ProfileCandidatePicker
                        services={roles}
                        requiredRole={original.profile.role}
                        executionTarget={{
                          capability: target.capability.alias,
                          contract: targetContract(target),
                          resultOutcome: original.build.result_outcome,
                          minimumElapsedMillis: profileTimeRequirement(
                            review.draft.root.nodes.find((node) => node.key === original.node)!,
                            original.profile,
                          ),
                        }}
                        onSelect={(profile) => void chooseProfile(original, profile)}
                      />
                    </fieldset>
                  ) : null}
                </section>
              );
            })}
            {!busy && !error && !review.groups.length && !schemaChanges.length ? (
              <p>{t('factory.dependenciesCurrent')}</p>
            ) : null}
            {installationChanged ? (
              <p role="alert">{t('factory.dependencyReviewChanged')}</p>
            ) : null}
            {stale ? <p role="alert">{t('factory.accessReviewStale')}</p> : null}
            <div className={styles.actions}>
              <button type="button" onClick={cancel}>
                {t('factory.cancelSetup')}
              </button>
              <button
                type="button"
                disabled={
                  disabled ||
                  busy ||
                  !!error ||
                  installationChanged ||
                  stale ||
                  (!review.groups.length && !schemaChanges.length) ||
                  !review.proposal ||
                  review.problems.length > 0 ||
                  updates(review).length !== review.groups.length
                }
                onClick={() => void apply()}
              >
                {t('factory.applyToDraft')}
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </>
  );
}
