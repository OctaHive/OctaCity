import type { components } from '../../.generated/api/schema';
import { managementApi, requireManagementResponse } from './client';

export type JobEventPage = components['schemas']['JobEventPage'];
export type JobEventResource = components['schemas']['JobEventResource'];
export type JobResource = components['schemas']['JobResource'];
export type JobEventTarget = Pick<JobResource, 'event_cursor' | 'id' | 'state' | 'terminal'>;
export interface JobEventRequest {
  afterSequence: number;
  waitMilliseconds: number;
}
export interface JobEventSource {
  getJob(jobId: string, signal?: AbortSignal): Promise<JobEventTarget>;
  getJobEvents(jobId: string, request: JobEventRequest, signal: AbortSignal): Promise<JobEventPage>;
}
// Shared authorized reader; Factory views acquire the same independent Job-event rights as Builds.
export const jobEventsApi = {
  async getJob(jobId, signal) {
    const { data } = await managementApi.GET('/api/v1/jobs/{job_id}', {
      params: { path: { job_id: jobId } },
      signal: signal ?? null,
    });
    return requireManagementResponse(data);
  },
  async getJobEvents(jobId, request, signal) {
    const { data } = await managementApi.GET('/api/v1/jobs/{job_id}/events', {
      params: {
        path: { job_id: jobId },
        query: {
          after: request.afterSequence,
          limit: 256,
          wait_ms: request.waitMilliseconds,
        },
      },
      signal,
    });
    return requireManagementResponse(data);
  },
} satisfies JobEventSource;
