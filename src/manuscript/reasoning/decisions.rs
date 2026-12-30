use super::*;

/// Indices refer to the reading that supplied this decision and its evidence.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionExplanation {
    pub decision: u32,
    /// Prior reader-visible statement of the same character's objective, in discourse order.
    pub disclosed_goal: Option<u32>,
    pub grounds: Vec<u32>,
    pub sources: Vec<u32>,
    pub questions: Vec<String>,
    pub truncated: bool,
}

impl NarrativeReading {
    pub(in crate::manuscript) fn incomplete_evidence(&self) -> bool {
        self.reasoning_limited || self.omitted_observations > 0 || self.omitted_relations > 0
    }

    /// Follow supported premises to their sources without treating a motive as a cause.
    pub fn decisions(&self) -> Vec<DecisionExplanation> {
        use InferenceKind::*;
        use NarrativeRole::*;
        if !self
            .observations
            .iter()
            .any(|o| o.fact.role == Decision && o.fact.value)
        {
            return Vec::new();
        }
        let mut by_anchor = vec![Vec::new(); self.observations.len()];
        for (i, row) in self.inferences.iter().enumerate() {
            if matches!(
                row.kind,
                Dependency | Trajectory | KnowledgeSource | TextualCause | TemporalConstraint
            ) && let Some(rows) = by_anchor.get_mut(row.anchor as usize)
            {
                rows.push(i as u32);
            }
        }
        let mut decisions = Vec::new();
        let mut goals = BTreeMap::new();
        for (i, action) in self.observations.iter().enumerate() {
            let topic = (
                &action.fact.actor,
                &action.fact.thread,
                &action.fact.counterpart,
            );
            if action.fact.role == Intention && action.reader_visible && action.fact.actor.is_some()
            {
                if action.fact.value {
                    goals.insert(topic, i as u32);
                } else {
                    goals.remove(&topic);
                }
            }
            if action.fact.role != Decision || !action.fact.value {
                continue;
            }
            let decision = i as u32;
            let disclosed_goal = goals.get(&topic).copied();
            let mut grounds = Vec::new();
            let mut sources = Vec::new();
            let mut truncated = self.incomplete_evidence();
            let mut questions = Vec::new();
            let mut pending = vec![decision];
            let mut visited = BTreeSet::from([decision]);
            const TRACE_LIMIT: usize = 128;
            'walk: while let Some(anchor) = pending.pop() {
                let Some(rows) = by_anchor.get(anchor as usize) else {
                    continue;
                };
                for &index in rows {
                    if grounds.len() + sources.len() >= TRACE_LIMIT {
                        truncated = true;
                        break 'walk;
                    }
                    let row = &self.inferences[index as usize];
                    if anchor == decision {
                        grounds.push(index);
                    } else {
                        sources.push(index);
                    }
                    if revision::grounded(row.status) {
                        let witnesses = row
                            .support
                            .iter()
                            .chain(row.proofs.iter().flat_map(|proof| &proof.observations));
                        for &witness in witnesses {
                            if visited.contains(&witness) {
                                continue;
                            }
                            if visited.len() >= TRACE_LIMIT {
                                truncated = true;
                                break;
                            }
                            visited.insert(witness);
                            pending.push(witness);
                        }
                    } else if row.kind == Dependency
                        && matches!(
                            row.status,
                            SupportStatus::Unsupported
                                | SupportStatus::Contradicted
                                | SupportStatus::Unresolved
                                | SupportStatus::Unknown
                        )
                    {
                        let observation = &self.observations[anchor as usize];
                        if let Some(need) = row
                            .premise
                            .and_then(|p| observation.premises.get(usize::from(p)))
                        {
                            let person = need.fact.actor.as_deref().unwrap_or("the character");
                            let question = match need.fact.role {
                                Knowledge if need.fact.value => format!(
                                    "How did {person} learn “{}” before this point?",
                                    need.fact.thread
                                ),
                                Intention if need.fact.value => format!(
                                    "What shows {person} wanted “{}” at this point?",
                                    need.fact.thread
                                ),
                                Custody | Presence | Access if need.fact.value => format!(
                                    "What put “{}” within reach of {person} at this point?",
                                    need.fact.thread
                                ),
                                _ => format!(
                                    "What establishes “{}” as {} before this point?",
                                    need.fact.thread,
                                    if need.fact.value { "true" } else { "false" }
                                ),
                            };
                            questions.push(fit_explanation(question));
                        } else {
                            questions.push(format!(
                                "Which earlier passage establishes the condition for “{}”?",
                                observation.fact.thread
                            ));
                        }
                    }
                }
            }
            if grounds.is_empty()
                && !truncated
                && let Some(goal) = disclosed_goal
            {
                questions.push(format!(
                    "Does the earlier goal in “{}” still apply when {} makes this choice?",
                    self.observations[goal as usize].source.quote,
                    action.fact.actor.as_deref().unwrap_or("the character")
                ));
            } else if grounds.is_empty() && !truncated {
                questions.push(format!(
                    "What did {} know or want that led to “{}”?",
                    action.fact.actor.as_deref().unwrap_or("the character"),
                    action.source.quote
                ));
            }
            decisions.push(DecisionExplanation {
                decision,
                disclosed_goal,
                grounds,
                sources,
                questions,
                truncated,
            });
        }
        decisions
    }
}
