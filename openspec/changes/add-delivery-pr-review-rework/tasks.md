## 1. Observe the exact PR head

- [x] 1.1 Add GitHub review-reader contract tests for scoped human review, check producer identity, pagination and stale heads. Extend the installed reader and verify that unbound, unauthorized, malformed and incomplete feedback carries no authority.
- [x] 1.2 Implement policy-based check reconciliation with Red/Green cases for a required test failure, a successful retry on the same SHA, a spoofed or optional check, and infrastructure or unknown outcomes. Verify the exact workflow job and PR, select the latest workflow run before selecting the job attempt, and read each suite once per pass. Reject inconsistent check and job pages before reading their continuation and keep the policy in the application layer.

## 2. Poll and admit recoverably

- [x] 2.1 Enroll one monitor from a confirmed Delivery receipt with an enabled policy and qualify restart, bounded polling, provider backoff and revoked access. Assert that waiting allocates no Run slot, Build, Agent or model tokens.
- [x] 2.2 Persist trigger identities and the rework intent through ordinary Work admission. Use PostgreSQL concurrency and restart tests to prove one active Run per PR and one Run per accepted intent, including lost admission acknowledgements.
- [x] 2.3 Verify that a mixed observation yields one frozen input, later signals remain pending for reassessment, closure or merge stops polling, and automatic rounds are bounded across head updates.

## 3. Execute within Delivery

- [x] 3.1 Publish a versioned opt-in rework entry in the existing Delivery preset. Verify explicit enablement, preserved legacy Flow and Run contracts, and reuse of the pinned Issue and original publication lineage.
- [x] 3.2 Route the exact reviewed head and bounded findings to Coder. Verify fresh independent review and required public and protected validation on the new candidate, including rejection of missing, mismatched and unavailable evidence and prevention of protected material disclosure.

## 4. Update the original PR

- [x] 4.1 Add a separately versioned trusted update operation and an adapter contract test for the expected-head fence. Verify that only the original branch advances by one verified commit and that stale heads, retargeting and revoked write authority prevent a new write.
- [x] 4.2 Reconcile acknowledged and unacknowledged branch updates and managed summaries under the same retained publication identity. Verify one commit, one PR, safe replay after a lost response and preservation of other PR content.

## 5. Show and qualify the complete journey

- [ ] 5.1 Extend the existing scoped Issue and Run views. Test waiting, queued, active, blocked and terminal states, last observation time, safe failure reasons, exact SHA links and historical verification results.
- [ ] 5.2 Cover review-driven and check-driven rework through the released preset in a disposable test environment. Verify restart deduplication, exact verified commit publication to the existing PR, the conflict path and a second observation cycle for the new head.
- [ ] 5.3 Document enablement, eligible reviewers and checks, limits, recovery and legacy behavior. Validate the OpenSpec change and run the relevant repository checks.
