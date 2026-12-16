//! Resolves exact recorded Flow projections for consumers of retained evidence.

use crate::FactoryRunSnapshot;
use octacity_server_factory::{
  FlowDataMapping, FlowDefinition, FlowGateProgram, FlowInputRead, FlowNodeDefinition, FlowNodeInput, FlowNodeRecord,
  FlowOutcomeDefinition, FlowOutcomeKind, FlowRecordReference, FlowRecordView, MAX_FLOW_SCHEMA_ENTRIES,
};

/// Successful producer and metadata selected through the consumer's recorded inputs.
pub struct SelectedFlowRecordSource<'a> {
  /// The selected producer in the frozen definition.
  pub producer: &'a FlowNodeDefinition,
  /// The successful outcome recorded by the producer.
  pub result: &'a FlowOutcomeDefinition,
  /// The exact retained result referenced by the input.
  pub record: &'a FlowNodeRecord,
  /// The selected JSON pointer in the producer metadata.
  pub path: String,
}

impl FactoryRunSnapshot {
  /// Retrieves an exact retained record, checking both attempt and content identity.
  pub fn record_for_reference(&self, reference: &FlowRecordReference) -> Option<&FlowNodeRecord> {
    self.flow.data.records.iter().find(|record| {
      record.node_attempt_id() == reference.node_attempt_id() && record.digest().ok() == Some(reference.digest())
    })
  }

  /// Follows a mapping with exactly one selected source in the frozen consumer input.
  pub fn selected_record_source_for_mapping<'a>(
    &'a self,
    definition: &'a FlowDefinition,
    input: &'a FlowNodeInput,
    mapping: &FlowDataMapping,
  ) -> Option<SelectedFlowRecordSource<'a>> {
    let [path]: [String; 1] = mapping
      .selected_source_paths(input.payload().value(), "")
      .try_into()
      .ok()?;
    self.selected_record_source(definition, input, path)
  }

  /// Resolves only copied data from the active projections in the retained Run.
  pub fn selected_record_source<'a>(
    &'a self,
    definition: &'a FlowDefinition,
    mut consumer: &'a FlowNodeInput,
    mut path: String,
  ) -> Option<SelectedFlowRecordSource<'a>> {
    for _ in 0..MAX_FLOW_SCHEMA_ENTRIES {
      let [
        FlowInputRead::Record {
          reference,
          view,
          path: projected,
        },
      ]: [FlowInputRead; 1] = self
        .flow
        .data
        .input_reads(&self.work, &self.admitted_flow, self.flow.runtime(), consumer, &path)
        .ok()?
        .try_into()
        .ok()?
      else {
        return None;
      };
      if !consumer.sources().contains(&reference) {
        return None;
      }
      let record = self.record_for_reference(&reference)?;
      consumer = record.input();
      let producer = definition.node(consumer.node())?;
      let result = producer
        .outcome(record.outcome())
        .filter(|outcome| outcome.kind() == FlowOutcomeKind::Success)?;
      path = match view {
        FlowRecordView::InputPayload => projected,
        FlowRecordView::Payload => {
          let [source]: [String; 1] = FlowGateProgram::from_node(producer)
            .ok()?
            .recorded_output_sources(record, &projected)
            .ok()?
            .try_into()
            .ok()?;
          source
        }
        FlowRecordView::Metadata => {
          return Some(SelectedFlowRecordSource {
            producer,
            result,
            record,
            path: projected,
          });
        }
        FlowRecordView::PrimaryArtifact => return None,
      };
    }
    None
  }
}
