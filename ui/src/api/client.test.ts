import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  MANAGEMENT_ERROR_CODES,
  ManagementApiError,
  createManagementApiClient,
  idempotencyHeaders,
  requestIdFromResponse,
  versionedMutationHeaders,
} from './client';

const OPENAPI_PATH = '/api/v1/openapi.json';
const REQUEST_ID = '33333333-3333-4333-8333-333333333333';
const CONSOLE_ORIGIN = 'https://console.example';

beforeEach(() => {
  vi.stubGlobal('location', { origin: CONSOLE_ORIGIN });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function jsonResponse(body: unknown, status: number, headers: Record<string, string> = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json', ...headers },
  });
}

async function captureApiError(request: Promise<unknown>) {
  try {
    await request;
  } catch (error) {
    expect(error).toBeInstanceOf(ManagementApiError);
    if (error instanceof ManagementApiError) {
      return error;
    }
    throw error;
  }
  throw new Error('Expected the management API request to fail');
}

describe('management API request boundary', () => {
  it('uses only the relative management path and omits browser credentials', async () => {
    const requests: Request[] = [];
    const fetch = vi.fn(async (request: Request) => {
      requests.push(request);
      return jsonResponse({}, 200, { 'x-request-id': REQUEST_ID });
    });
    const client = createManagementApiClient(fetch);

    await client.GET(OPENAPI_PATH);

    expect(fetch).toHaveBeenCalledOnce();
    expect(requests).toHaveLength(1);
    expect(requests[0]?.url).toBe(`${CONSOLE_ORIGIN}${OPENAPI_PATH}`);
    expect(requests[0]?.credentials).toBe('omit');
  });

  it('rejects an absolute API origin before fetch', async () => {
    const fetch = vi.fn(async () => jsonResponse({}, 200));
    const client = createManagementApiClient(fetch);

    await expect(
      client.GET(OPENAPI_PATH, { baseUrl: 'https://management.example' }),
    ).rejects.toThrow('Management API requests must use relative /api/v1 paths');
    expect(fetch).not.toHaveBeenCalled();
  });

  it('rejects any attempt to attach browser credentials', async () => {
    const fetch = vi.fn(async () => jsonResponse({}, 200));
    const client = createManagementApiClient(fetch);

    await expect(client.GET(OPENAPI_PATH, { credentials: 'include' })).rejects.toThrow(
      "Management API requests must use credentials: 'omit'",
    );
    expect(fetch).not.toHaveBeenCalled();
  });
});

describe('management API errors', () => {
  it.each(Object.keys(MANAGEMENT_ERROR_CODES))('normalizes the stable %s error', async (code) => {
    const status = code === 'rate_limited' ? 429 : 400;
    const client = createManagementApiClient(async () =>
      jsonResponse(
        { code, message: `Safe ${code} explanation`, request_id: REQUEST_ID },
        status,
        code === 'rate_limited'
          ? { 'retry-after': '7', 'x-request-id': REQUEST_ID }
          : { 'x-request-id': REQUEST_ID },
      ),
    );

    const error = await captureApiError(client.GET(OPENAPI_PATH));

    expect(error).toMatchObject({
      code,
      message: `Safe ${code} explanation`,
      requestId: REQUEST_ID,
      retryAfterMilliseconds: code === 'rate_limited' ? 7_000 : null,
      status,
    });
  });

  it.each([
    ['1', 1_000],
    ['60', 60_000],
    ['61', 60_000],
    ['0', null],
    ['1.5', null],
    ['tomorrow', null],
  ])('bounds Retry-After %s to %s milliseconds', async (retryAfter, expected) => {
    const client = createManagementApiClient(async () =>
      jsonResponse({ code: 'rate_limited', message: 'Slow down', request_id: REQUEST_ID }, 429, {
        'retry-after': retryAfter,
        'x-request-id': REQUEST_ID,
      }),
    );

    const error = await captureApiError(client.GET(OPENAPI_PATH));

    expect(error.retryAfterMilliseconds).toBe(expected);
  });

  it('uses a validated response header for correlation when the error body is invalid', async () => {
    const client = createManagementApiClient(
      async () =>
        new Response('<html>proxy failure</html>', {
          status: 502,
          headers: { 'x-request-id': REQUEST_ID },
        }),
    );

    const error = await captureApiError(client.GET(OPENAPI_PATH));

    expect(error).toMatchObject({
      code: 'invalid_response',
      message: 'The management API returned an invalid error response.',
      requestId: REQUEST_ID,
      retryAfterMilliseconds: null,
      status: 502,
    });
  });

  it('does not expose transport error details', async () => {
    const client = createManagementApiClient(async () => {
      throw new Error('private proxy diagnostics');
    });

    const error = await captureApiError(client.GET(OPENAPI_PATH));

    expect(error).toMatchObject({
      code: 'transport_failure',
      message: 'The management API could not be reached.',
      requestId: null,
      retryAfterMilliseconds: null,
      status: null,
    });
    expect(error.message).not.toContain('private proxy diagnostics');
  });
});

describe('management API request metadata', () => {
  it('extracts only a bounded visible request identity', () => {
    expect(
      requestIdFromResponse(new Response(null, { headers: { 'x-request-id': REQUEST_ID } })),
    ).toBe(REQUEST_ID);
    expect(
      requestIdFromResponse(new Response(null, { headers: { 'x-request-id': '' } })),
    ).toBeNull();
    expect(
      requestIdFromResponse(new Response(null, { headers: { 'x-request-id': 'x'.repeat(129) } })),
    ).toBeNull();
  });

  it('builds validated idempotency headers', () => {
    expect(idempotencyHeaders(REQUEST_ID)).toEqual({ 'Idempotency-Key': REQUEST_ID });
    expect(() => idempotencyHeaders('')).toThrow('Invalid idempotency key');
    expect(() => idempotencyHeaders(' invalid ')).toThrow('Invalid idempotency key');
    expect(() => idempotencyHeaders('ключ')).toThrow('Invalid idempotency key');
    expect(() => idempotencyHeaders('x'.repeat(129))).toThrow('Invalid idempotency key');
  });

  it('builds a canonical strong precondition from a positive safe version', () => {
    expect(versionedMutationHeaders(REQUEST_ID, 7)).toEqual({
      'Idempotency-Key': REQUEST_ID,
      'If-Match': '"7"',
    });
    expect(() => versionedMutationHeaders(REQUEST_ID, 0)).toThrow('Invalid resource version');
    expect(() => versionedMutationHeaders(REQUEST_ID, 1.5)).toThrow('Invalid resource version');
    expect(() => versionedMutationHeaders(REQUEST_ID, Number.MAX_SAFE_INTEGER + 1)).toThrow(
      'Invalid resource version',
    );
  });

  it('applies the generated operation headers to idempotent and versioned mutations', async () => {
    const requests: Request[] = [];
    const client = createManagementApiClient(async (request) => {
      requests.push(request);
      return jsonResponse({}, 200, { 'x-request-id': REQUEST_ID });
    });

    await client.POST('/api/v1/builds/{build_id}/cancel', {
      params: {
        header: idempotencyHeaders(REQUEST_ID),
        path: { build_id: 'build-01' },
      },
    });
    await client.POST('/api/v1/builds/{build_id}/retention/hold/release', {
      params: {
        header: versionedMutationHeaders(REQUEST_ID, 7),
        path: { build_id: 'build-01' },
      },
    });

    expect(requests[0]?.headers.get('idempotency-key')).toBe(REQUEST_ID);
    expect(requests[0]?.headers.has('if-match')).toBe(false);
    expect(requests[1]?.headers.get('idempotency-key')).toBe(REQUEST_ID);
    expect(requests[1]?.headers.get('if-match')).toBe('"7"');
  });
});

it('retains the exact access conflict while dropping private nested diagnostics', async () => {
  const access_conflict = {
    profile: {
      project_id: '11111111-1111-4111-8111-111111111111',
      id: '22222222-2222-4222-8222-222222222222',
      version: 3,
      digest: 'a'.repeat(64),
    },
    name: 'Delivery',
    category: 'plugins',
    required: { identity: 'codex', version: '0.10.0', digest: 'b'.repeat(64) },
  };
  const client = createManagementApiClient(async () =>
    jsonResponse(
      {
        code: 'invalid_request',
        message: 'application command is invalid',
        request_id: REQUEST_ID,
        diagnostics: {
          errors: [
            {
              field: '/permission_ceiling',
              code: 'access_profile_conflict',
              node: 'protected_tests',
              ceiling: 'project_policy',
              access_conflict: {
                ...access_conflict,
                raw: 'private',
                required: { ...access_conflict.required, token: 'private' },
              },
            },
          ],
        },
      },
      400,
    ),
  );
  const error = await captureApiError(client.GET(OPENAPI_PATH));
  expect(error.validationIssues).toEqual([
    {
      field: '/permission_ceiling',
      code: 'access_profile_conflict',
      node: 'protected_tests',
      ceiling: 'project_policy',
      access_conflict,
    },
  ]);
  expect(JSON.stringify(error.validationIssues)).not.toContain('private');
});

it('keeps a valid long policy name in a public access diagnostic', async () => {
  const client = createManagementApiClient(async () =>
    jsonResponse(
      {
        code: 'invalid_request',
        message: 'Invalid access profile',
        request_id: REQUEST_ID,
        diagnostics: {
          errors: [
            {
              field: '/permission_ceiling',
              code: 'access_profile_conflict',
              access_conflict: {
                profile: {
                  project_id: '11111111-1111-4111-8111-111111111111',
                  id: '22222222-2222-4222-8222-222222222222',
                  version: 3,
                  digest: 'a'.repeat(64),
                },
                name: 'A'.repeat(1500),
                category: 'plugins',
                required: { identity: 'codex', version: '0.10.0', digest: 'b'.repeat(64) },
              },
            },
          ],
        },
      },
      400,
    ),
  );
  const error = await captureApiError(client.GET(OPENAPI_PATH));
  expect(error.validationIssues[0]?.access_conflict?.name.length).toBe(1500);
});

it('retains only bounded public validation field codes from an error without exposing arbitrary diagnostics', async () => {
  const client = createManagementApiClient(async () =>
    jsonResponse(
      {
        code: 'invalid_request',
        message: 'The definition is invalid.',
        request_id: REQUEST_ID,
        diagnostics: {
          errors: [{ field: '/root/entry', code: 'invalid_contract', node: 'private-node' }],
          unavailable_references: ['private-resource'],
          provider_payload: 'secret',
        },
      },
      400,
    ),
  );
  const error = await captureApiError(client.GET(OPENAPI_PATH));
  expect(error.validationIssues).toEqual([{ field: '/root/entry', code: 'invalid_contract' }]);
  expect(JSON.stringify(error.validationIssues)).not.toContain('private');
});

it.each([
  'budget_exceeds_ceiling',
  'concurrency_exceeds_ceiling',
  'unmapped_legacy_policy',
  'launch_policy_denied',
  'permission_exceeds_ceiling',
])('retains the authoritative %s validation code', async (code) => {
  const client = createManagementApiClient(async () =>
    jsonResponse(
      {
        code: 'invalid_request',
        message: 'Requested limit exceeds its ceiling.',
        request_id: REQUEST_ID,
        diagnostics: { errors: [{ field: '/execution/budget', code }] },
      },
      400,
    ),
  );
  const error = await captureApiError(client.GET(OPENAPI_PATH));
  expect(error.validationIssues).toEqual([{ field: '/execution/budget', code }]);
});

it('keeps both safe outcome locations and the name of their conflicting Issue slot', async () => {
  const errors = ['measure', 'review'].map((node) => ({
    field: '/outcomes/0/issue_presentation',
    code: 'ambiguous_issue_presentation_slot',
    node,
    outcome: `${node}-done`,
    issue_slot: 'assessment',
  }));
  const client = createManagementApiClient(async () =>
    jsonResponse(
      {
        code: 'invalid_request',
        message: 'The definition is invalid.',
        request_id: REQUEST_ID,
        diagnostics: { errors },
      },
      400,
    ),
  );
  const error = await captureApiError(client.GET(OPENAPI_PATH));
  expect(error.validationIssues).toEqual(errors);
});

it.each(['flow_definition', 'installation', 'installed_runtime_policy'])(
  'retains only closed %s metadata needed to explain an authoritative execution ceiling',
  async (ceiling) => {
    const client = createManagementApiClient(async () =>
      jsonResponse(
        {
          code: 'invalid_request',
          message: 'private remote message',
          request_id: REQUEST_ID,
          diagnostics: {
            errors: [
              {
                field: '/budget',
                node: 'private-node',
                code: 'budget_exceeds_ceiling',
                ceiling,
                resource: 'tokens',
                requested: 150000,
                maximum: 100000,
                secret: 'private-token',
              },
              {
                field: '/budget',
                code: 'invalid_contract',
                node: 'private user text!',
                ceiling: 'private provider data',
                resource: 'unknown',
                requested: 'private',
                maximum: -1,
              },
            ],
          },
        },
        400,
      ),
    );
    const error = await captureApiError(client.GET(OPENAPI_PATH));
    expect(error.validationIssues).toEqual([
      {
        field: '/budget',
        code: 'budget_exceeds_ceiling',
        ceiling,
        resource: 'tokens',
        requested: 150000,
        maximum: 100000,
      },
      { field: '/budget', code: 'invalid_contract' },
    ]);
    expect(JSON.stringify(error.validationIssues)).not.toContain('private');
  },
);

it.each(['execution_contract_unavailable', 'retained_execution_unavailable'])(
  'retains the bounded %s blocker and its exact step location',
  async (code) => {
    const definition = {
      id: '11111111-1111-4111-8111-111111111111',
      version: 2,
      digest: 'a'.repeat(64),
    };
    const client = createManagementApiClient(async () =>
      jsonResponse(
        {
          code: 'invalid_request',
          message: 'application command is invalid',
          request_id: REQUEST_ID,
          diagnostics: {
            errors: [
              {
                field: '/build/execution_contract',
                code,
                definition,
                node: 'implementation',
                provider_payload: 'private',
              },
            ],
          },
        },
        400,
      ),
    );
    const error = await captureApiError(client.GET(OPENAPI_PATH));
    expect(error.validationIssues).toEqual([
      { field: '/build/execution_contract', code, definition, node: 'implementation' },
    ]);
    expect(JSON.stringify(error.validationIssues)).not.toContain('private');
  },
);
