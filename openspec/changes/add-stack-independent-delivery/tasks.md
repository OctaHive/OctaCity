## 1. Restore Delivery images on demand

- [x] 1.1 Resolve an exact retained image when a Build needs it through the ordinary Agent preparation path. Test a warm hit, restoration from an original archive, and a missing or mismatched historical image without registry fallback to another version.
- [x] 1.2 Remove historical archive scanning and imports from both Agent startup paths once exact Build recovery is available. Test an installed stand fixture with both caches empty and multiple retained images, then resume one saved Run and verify that only its image is restored.

## 2. Bind Project environments and dependencies

- [x] 2.1 Add reviewed versioned environment bindings to the existing Project and Build configuration contracts. Test configuration validation for an explicitly empty dependency set, unauthorized sources and a command or platform mismatch.
- [x] 2.2 Resolve the approved binding into the existing Run snapshot and materialize verified inputs for each exact Build source. Test deferred steps, untaken branches, lost acknowledgement replay and an installation update between admission and execution.
- [x] 2.3 Implement bounded preparation with scoped source access, verified content and existing readiness and Run diagnostics. Test denied sources, digest mismatch, timeout, interruption and preservation of verification isolation.

## 3. Reuse prepared content safely

- [ ] 3.1 Publish and reuse verified preparation results by authorized scope and exact inputs. Test concurrent equivalent requests, reuse across commits with identical dependency inputs and misses after a platform, image, contract or lockfile change.
- [ ] 3.2 Integrate cache recovery and retention with existing storage ownership. Test corrupted and partial entries, access revocation, Project isolation and eviction that preserves in-use content and the sole retained recovery copy.

## 4. Qualify Delivery across stacks

- [ ] 4.1 Publish the Project-selected environment binding through the existing Delivery preset and configure OctaCity's current offline UI and Rust checks as an explicit Project selection. Test that publication without compatible required environments returns the prerequisite and that existing Flow versions keep their bindings and manual limits.
- [ ] 4.2 Run baseline, candidate and PR rework verification through the selected environments. Test the same check plan on exact inputs, a candidate lockfile change, and denial of publication when mandatory checks or dependency preparation cannot establish trusted evidence.
- [ ] 4.3 Exercise the published Delivery Flow in disposable environments against OctaCity and a second non-browser stack. Verify an initial run, cache reuse and recovery of a previously admitted legacy Run after restart without running a pipeline on the shared stand.
- [ ] 4.4 Update operator documentation with preparation sources, configuration examples, cache and disk behavior, diagnostics and legacy recovery. Validate the OpenSpec change and run the focused configuration, admission, Build preparation and installer regression suites.
