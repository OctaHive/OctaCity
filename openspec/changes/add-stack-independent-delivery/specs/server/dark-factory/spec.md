## ADDED Requirements

### Requirement: Project configuration selects prepared execution environments

For a Flow that selects Project-managed execution environments, the reviewed Project configuration SHALL bind each required execution role or check to a versioned preparation contract. The contract SHALL identify commands, the qualified platform and exact base environment, declared dependency inputs, authorized sources and applicable execution limits. It SHALL support a step with an explicitly empty dependency set. Run admission SHALL retain the approved contract and exact toolchain binding through the existing execution dependency snapshot. Build preparation SHALL resolve the declared inputs from the exact source for that invocation and retain the verified environment and dependency identity before dispatch.

Preparation SHALL occur only when an executable step needs it, within the applicable authority and resource bounds. Source changes and model output SHALL NOT grant registry, network or credential access. Verification SHALL consume the prepared inputs with the original permissions and isolation. Missing, disallowed or incompatible preparation inputs SHALL produce a specific diagnostic and leave the required check without passing evidence.

#### Scenario: An admitted Run reaches a configured execution step

- **WHEN** a queued Run reaches a step whose declared inputs are available at an exact source revision
- **THEN** preparation uses the contract retained by that Run and records the concrete environment and verified dependency set for the Build
- **AND** preparation for an untaken branch does not run

#### Scenario: A new configuration is published while an earlier Run waits

- **WHEN** the Project changes its preparation contract after admission
- **THEN** retry and deferred execution retain the original approved contract and the exact prepared inputs already recorded for that source
- **AND** new Runs resolve environments under the existing reviewed dependency adoption rules

#### Scenario: Required preparation fails

- **WHEN** a required environment cannot be obtained, fails an integrity check, is outside approved sources or exceeds its preparation budget
- **THEN** existing readiness or Run details identify the affected step or prerequisite and its failure category without exposing credentials or private output
- **AND** the failure leaves no passing check and is distinguishable from a failed repository test

### Requirement: Prepared dependency content is verified and reusable

Preparation SHALL reuse complete, verified environment and dependency content when the request matches the authorized cache scope, resolved environment, preparation contract, platform and exact dependency inputs. Equivalent requests within the same scope SHALL share the prepared result. A cache entry SHALL become visible only after complete verification. The system SHALL enforce current authorization before serving a hit and preserve isolation across Projects. Cache eviction SHALL preserve in-use content and any sole recovery copy for a retained execution. Recovering a cache miss for a retained Build SHALL verify the same content identity before use.

#### Scenario: Equivalent requests reuse verified preparation

- **WHEN** repeated or concurrent Builds request the same preparation under the same authorization scope
- **THEN** they receive the same verified immutable result without repeating a completed download or treating a partial download as available
- **AND** each Build retains its own source and execution provenance

#### Scenario: Dependency inputs change or a cached object is unusable

- **WHEN** the platform, image, preparation contract or declared dependency input changes, or an exact cache entry is incomplete or corrupt
- **THEN** preparation uses a verified result for the resulting request and a partially populated or mismatched entry cannot reach execution
- **AND** an unavailable retained identity yields a specific failure without adopting another version

#### Scenario: A different Project requests identical bytes

- **WHEN** another Project lacks access to a prepared object's scope
- **THEN** it cannot read the object or its metadata through the preparation cache
