## ADDED Requirements

### Requirement: Local Delivery images are restored on demand

The local stand SHALL prepare environments for installation prerequisites and authorized execution demand. Ordinary startup and Agent registration SHALL avoid eager import of historical Delivery archives into Agent caches. When execution requires an exact retained image, the stand SHALL reuse verified local content or recover it from an original archive or another approved source for the same identity. The stand SHALL retain configurations, image references and recovery archives required by saved Runs and keep existing Agent isolation. A missing historical image SHALL affect only operations that require it.

#### Scenario: A stand with historical archives restarts

- **WHEN** an existing stand starts with empty Delivery image caches and no execution requires an older image
- **THEN** it starts its services and registers the Agents without importing the historical archive set
- **AND** its saved configurations, archive bytes and Run history remain available

#### Scenario: A retained Run needs its old image after cache eviction

- **WHEN** the appropriate Agent is about to execute a retained Run whose pinned image is absent from its cache
- **THEN** it obtains and verifies only the required image through the approved recovery path before dispatch or execution proceeds
- **AND** repeated attempts reuse the verified image while it is available

#### Scenario: An exact historical image cannot be restored

- **WHEN** a retained execution has no verifiable recovery source for its image
- **THEN** the affected execution reports the unavailable exact identity
- **AND** the stand and unrelated Runs using other prepared environments remain usable
