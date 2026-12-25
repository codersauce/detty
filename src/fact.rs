//! Answers that carry their evidence and how certain they are.

use std::fmt;

/// How much an answer can be relied on.
///
/// Three words instead of a percentage, because each has a plain meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Certainty {
    /// Could be old, inherited or forwarded. Most environment variables.
    Hint,
    /// Strong, with known ways to be wrong.
    Likely,
    /// The thing itself said so, or the kernel, or the user decided it.
    Certain,
}

impl Certainty {
    /// The lower-case word used in output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hint => "hint",
            Self::Likely => "likely",
            Self::Certain => "certain",
        }
    }
}

impl fmt::Display for Certainty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The layer that a piece of evidence comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Source {
    /// The user or the program decided it.
    Override,
    /// An environment variable of this process, or of the client it was found in.
    Environment,
    /// The parents of this process.
    ProcessTree,
    /// The kernel or files of the operating system.
    System,
    /// A multiplexer that was asked.
    Multiplexer,
    /// The terminal, or the multiplexer in its place, that was asked.
    Terminal,
    /// What is known about this kind of terminal.
    KnownTerminals,
}

impl Source {
    /// The lower-case words used in output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Override => "override",
            Self::Environment => "environment",
            Self::ProcessTree => "process tree",
            Self::System => "system",
            Self::Multiplexer => "multiplexer",
            Self::Terminal => "terminal",
            Self::KnownTerminals => "known terminals",
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether evidence speaks for the answer that was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stance {
    /// It supports the answer.
    For,
    /// It supports a different answer.
    Against,
    /// It was observed, but decides nothing.
    Neutral,
}

impl Stance {
    /// The lower-case word used in output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::For => "for",
            Self::Against => "against",
            Self::Neutral => "neutral",
        }
    }
}

/// One observation.
///
/// The text never contains host names, addresses or user names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    /// Where it was seen.
    pub source: Source,
    /// What was seen, in words.
    pub observation: String,
    /// Whether it supports the answer.
    pub stance: Stance,
}

/// What we can say about a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer<T> {
    /// We know, with this certainty.
    Known {
        /// The answer itself.
        value: T,
        /// How much to rely on it.
        certainty: Certainty,
    },
    /// We looked, and can't say.
    Unknown {
        /// The reason, in words.
        why: String,
    },
    /// We asked, and the time was over before the answer came. Asking again later
    /// can give one.
    NotInTime {
        /// The reason, in words.
        why: String,
    },
    /// We didn't look.
    NotAsked {
        /// The reason, in words.
        why: String,
    },
}

/// An answer together with everything that was observed about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact<T> {
    answer: Answer<T>,
    evidence: Vec<Evidence>,
}

impl<T> Fact<T> {
    /// The answer: known, unknown or not asked.
    #[must_use]
    pub const fn answer(&self) -> &Answer<T> {
        &self.answer
    }

    /// The value, if it is known with any certainty.
    #[must_use]
    pub const fn value(&self) -> Option<&T> {
        match &self.answer {
            Answer::Known { value, .. } => Some(value),
            _ => None,
        }
    }

    /// How certain a known answer is.
    #[must_use]
    pub const fn certainty(&self) -> Option<Certainty> {
        match &self.answer {
            Answer::Known { certainty, .. } => Some(*certainty),
            _ => None,
        }
    }

    /// Everything observed, also what speaks against the answer.
    #[must_use]
    pub fn evidence(&self) -> &[Evidence] {
        &self.evidence
    }

    /// The same answer in another type, with the same evidence.
    pub(crate) fn map<U>(&self, convert: impl FnOnce(&T) -> U) -> Fact<U> {
        self.and_then(|value, certainty| Fact {
            answer: Answer::Known {
                value: convert(value),
                certainty,
            },
            evidence: self.evidence.clone(),
        })
    }

    /// Answers another question from this value. Without a value, the other
    /// question is open for the same reason.
    pub(crate) fn and_then<U>(&self, answer: impl FnOnce(&T, Certainty) -> Fact<U>) -> Fact<U> {
        let open = match &self.answer {
            Answer::Known { value, certainty } => return answer(value, *certainty),
            Answer::Unknown { why } => Answer::Unknown { why: why.clone() },
            Answer::NotInTime { why } => Answer::NotInTime { why: why.clone() },
            Answer::NotAsked { why } => Answer::NotAsked { why: why.clone() },
        };
        Fact {
            answer: open,
            evidence: self.evidence.clone(),
        }
    }

    /// A question that nobody looked into.
    pub(crate) fn not_asked(why: impl Into<String>) -> Self {
        Self {
            answer: Answer::NotAsked { why: why.into() },
            evidence: Vec::new(),
        }
    }

    /// An answer that rests on a single observation.
    pub(crate) fn known(
        value: T,
        certainty: Certainty,
        source: Source,
        observation: impl Into<String>,
    ) -> Self {
        Self {
            answer: Answer::Known { value, certainty },
            evidence: vec![Evidence {
                source,
                observation: observation.into(),
                stance: Stance::For,
            }],
        }
    }
}

impl<T: PartialEq> Fact<T> {
    /// Adds what was found later. The newer answer wins if it is at least as
    /// certain; the evidence of both stays.
    pub(crate) fn weigh(&mut self, newer: Self) {
        let is_known = newer.value().is_some();
        let newer_wins = if is_known {
            newer.certainty() >= self.certainty()
        } else {
            self.value().is_none()
        };
        let agree = is_known && newer.value() == self.value();
        let mut loser = if newer_wins {
            std::mem::replace(self, newer)
        } else {
            newer
        };
        let is_answered = loser.value().is_some() && !agree;
        for evidence in &mut loser.evidence {
            if is_answered {
                evidence.stance = match evidence.stance {
                    Stance::For => Stance::Against,
                    _ => Stance::Neutral,
                };
            }
        }
        self.evidence.append(&mut loser.evidence);
    }

    /// Adds something worth showing that doesn't change the answer.
    pub(crate) fn note(&mut self, source: Source, observation: impl Into<String>) {
        self.evidence.push(Evidence {
            source,
            observation: observation.into(),
            stance: Stance::Neutral,
        });
    }

    /// The same answer, seen from further away: at most likely, with one more
    /// observation.
    pub(crate) fn seen_through(mut self, source: Source, observation: &str) -> Self {
        let mut stance = Stance::Neutral;
        if let Answer::Known { certainty, .. } = &mut self.answer {
            *certainty = Certainty::Likely.min(*certainty);
            stance = Stance::For;
        }
        self.evidence.push(Evidence {
            source,
            observation: observation.into(),
            stance,
        });
        self
    }

    /// Changes a known value in place.
    pub(crate) fn change(&mut self, change: impl FnOnce(&mut T)) {
        if let Answer::Known { value, .. } = &mut self.answer {
            change(value);
        }
    }
}

/// Collects claims about one question and then decides.
///
/// The most certain claim wins. If equally certain claims disagree, the answer is
/// unknown. No claim is lost: all of them end up in the evidence.
#[derive(Debug)]
pub(crate) struct Claims<T> {
    claims: Vec<Claim<T>>,
}

#[derive(Debug)]
struct Claim<T> {
    /// Nothing for an observation that decides nothing.
    value: Option<(T, Certainty)>,
    /// Speaks against whatever the answer is.
    disputes: bool,
    source: Source,
    observation: String,
}

impl<T: PartialEq> Claims<T> {
    pub(crate) const fn new() -> Self {
        Self { claims: Vec::new() }
    }

    /// Adds a claim: this observation says that the answer is `value`.
    pub(crate) fn claim(
        &mut self,
        value: T,
        certainty: Certainty,
        source: Source,
        observation: impl Into<String>,
    ) {
        self.claims.push(Claim {
            value: Some((value, certainty)),
            disputes: false,
            source,
            observation: observation.into(),
        });
    }

    /// Adds something worth showing that doesn't decide the question.
    pub(crate) fn note(&mut self, source: Source, observation: impl Into<String>) {
        self.claims.push(Claim {
            value: None,
            disputes: false,
            source,
            observation: observation.into(),
        });
    }

    /// Adds something that speaks against the answer without naming another one.
    pub(crate) fn dispute(&mut self, source: Source, observation: impl Into<String>) {
        self.claims.push(Claim {
            value: None,
            disputes: true,
            source,
            observation: observation.into(),
        });
    }

    /// Whether nothing claims an answer yet.
    pub(crate) fn is_undecided(&self) -> bool {
        self.claims.iter().all(|claim| claim.value.is_none())
    }

    /// Turns the claims for `general` into notes if the others agree on an answer that
    /// is a kind of it, so that a general answer doesn't dispute a more exact one.
    pub(crate) fn prefer_exact(&mut self, general: &T, is_kind_of_it: impl Fn(&T) -> bool) {
        let others = || {
            let values = self.claims.iter().filter_map(|claim| claim.value.as_ref());
            values.filter(|(value, _)| value != general)
        };
        let strongest = others().map(|(_, certainty)| *certainty).max();
        let mut leaders = others().filter(|(_, certainty)| Some(*certainty) == strongest);
        let is_exact = leaders.next().is_some_and(|(first, _)| {
            is_kind_of_it(first) && leaders.all(|(other, _)| other == first)
        });
        if is_exact {
            for claim in &mut self.claims {
                claim.value.take_if(|(value, _)| value == general);
            }
        }
    }

    /// Leaves the question open because somebody else has to be asked first.
    pub(crate) fn not_asked(self, why: impl Into<String>) -> Fact<T> {
        self.leave_open(Answer::NotAsked { why: why.into() })
    }

    /// Leaves the question open because the answer took too long.
    pub(crate) fn not_in_time(self, why: impl Into<String>) -> Fact<T> {
        self.leave_open(Answer::NotInTime { why: why.into() })
    }

    fn leave_open(self, answer: Answer<T>) -> Fact<T> {
        let evidence = self.claims.into_iter().map(|claim| Evidence {
            source: claim.source,
            observation: claim.observation,
            stance: Stance::Neutral,
        });
        Fact {
            answer,
            evidence: evidence.collect(),
        }
    }

    /// Decides. `otherwise` explains an unknown answer when nothing was claimed.
    pub(crate) fn decide(self, otherwise: &str) -> Fact<T> {
        let strongest = self
            .claims
            .iter()
            .filter_map(|claim| claim.value.as_ref().map(|(_, certainty)| *certainty))
            .max();
        let mut leaders = self
            .claims
            .iter()
            .filter_map(|claim| claim.value.as_ref())
            .filter(|(_, certainty)| Some(*certainty) == strongest);
        let first = leaders.next();
        let agreed = first.is_some_and(|(value, _)| leaders.all(|(other, _)| other == value));

        let stances: Vec<Stance> = self
            .claims
            .iter()
            .map(|claim| match (&claim.value, first) {
                (Some((value, _)), Some((winner, _))) if agreed => {
                    if value == winner {
                        Stance::For
                    } else {
                        Stance::Against
                    }
                }
                (None, Some(_)) if agreed && claim.disputes => Stance::Against,
                _ => Stance::Neutral,
            })
            .collect();

        let mut winner = None;
        let mut evidence = Vec::with_capacity(self.claims.len());
        for (claim, stance) in self.claims.into_iter().zip(stances) {
            evidence.push(Evidence {
                source: claim.source,
                observation: claim.observation,
                stance,
            });
            if stance == Stance::For
                && let Some((value, certainty)) = claim.value
                && winner.is_none()
                && Some(certainty) == strongest
            {
                winner = Some((value, certainty));
            }
        }

        let answer = match winner {
            Some((value, certainty)) => Answer::Known { value, certainty },
            None if strongest.is_some() => Answer::Unknown {
                why: "the signals disagree".into(),
            },
            None => Answer::Unknown {
                why: otherwise.into(),
            },
        };
        Fact { answer, evidence }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stances<T>(fact: &Fact<T>) -> Vec<Stance> {
        fact.evidence().iter().map(|e| e.stance).collect()
    }

    #[test]
    fn the_most_certain_claim_wins_and_the_others_stay_visible() {
        let mut claims = Claims::new();
        claims.claim("old", Certainty::Hint, Source::Environment, "a variable");
        claims.claim("new", Certainty::Certain, Source::ProcessTree, "a parent");
        let fact = claims.decide("nothing found");
        assert_eq!(fact.value(), Some(&"new"));
        assert_eq!(fact.certainty(), Some(Certainty::Certain));
        assert_eq!(stances(&fact), [Stance::Against, Stance::For]);
    }

    #[test]
    fn a_weaker_claim_that_agrees_does_not_lower_the_certainty() {
        let mut claims = Claims::new();
        claims.claim(1, Certainty::Hint, Source::Environment, "a variable");
        claims.claim(1, Certainty::Likely, Source::System, "a file");
        let fact = claims.decide("nothing found");
        assert_eq!(fact.certainty(), Some(Certainty::Likely));
        assert_eq!(stances(&fact), [Stance::For, Stance::For]);
    }

    #[test]
    fn equally_certain_claims_that_disagree_are_unknown() {
        let mut claims = Claims::new();
        claims.claim(1, Certainty::Hint, Source::Environment, "one");
        claims.claim(2, Certainty::Hint, Source::Environment, "two");
        let fact = claims.decide("nothing found");
        assert_eq!(
            fact.answer(),
            &Answer::Unknown {
                why: "the signals disagree".into()
            }
        );
        assert_eq!(fact.evidence().len(), 2);
    }

    #[test]
    fn a_newer_answer_wins_unless_it_is_less_certain() {
        let fact = |value, certainty| Fact::known(value, certainty, Source::Terminal, "a test");
        let mut one = fact(1, Certainty::Likely);
        one.weigh(fact(2, Certainty::Hint));
        assert_eq!(one.value(), Some(&1));
        assert_eq!(stances(&one), [Stance::For, Stance::Against]);
        one.weigh(fact(3, Certainty::Certain));
        assert_eq!(one.value(), Some(&3));
        assert_eq!(stances(&one)[..2], [Stance::For, Stance::Against]);
        // No answer doesn't replace one, but it replaces "not asked".
        one.weigh(Claims::new().not_in_time("late"));
        assert_eq!(one.value(), Some(&3));
        let mut open = Fact::<u8>::not_asked("a test");
        open.weigh(Claims::new().not_in_time("late"));
        assert!(matches!(open.answer(), Answer::NotInTime { .. }));
    }

    #[test]
    fn a_general_claim_yields_only_to_one_exact_answer() {
        let decide = |exact: &[(&'static str, Certainty)]| {
            let mut claims = Claims::new();
            claims.claim("fruit", Certainty::Certain, Source::Terminal, "it said so");
            for (value, certainty) in exact {
                claims.claim(*value, *certainty, Source::Environment, "a variable");
            }
            claims.prefer_exact(&"fruit", |value| matches!(*value, "apple" | "pear"));
            let fact = claims.decide("nothing found");
            (fact.value().copied(), fact.certainty())
        };
        let general = (Some("fruit"), Some(Certainty::Certain));
        let hint = Certainty::Hint;
        assert_eq!(decide(&[]), general);
        assert_eq!(decide(&[("apple", hint)]), (Some("apple"), Some(hint)));
        // Not one of them, or not clear which one.
        assert_eq!(decide(&[("stone", hint)]), general);
        assert_eq!(decide(&[("apple", hint), ("pear", hint)]), general);
        assert_eq!(
            decide(&[("apple", hint), ("stone", Certainty::Likely)]),
            general
        );
    }

    #[test]
    fn notes_alone_decide_nothing() {
        let mut claims = Claims::<u8>::new();
        claims.note(Source::ProcessTree, "stopped at process 1");
        let fact = claims.decide("nothing found");
        assert_eq!(
            fact.answer(),
            &Answer::Unknown {
                why: "nothing found".into()
            }
        );
        assert_eq!(stances(&fact), [Stance::Neutral]);
    }
}
