//! **What the tests of a document share**: the small values a test builds a
//! document from, and one document holding one of everything the session
//! format has to carry.
//!
//! Compiled for this crate's tests and, behind the `test-support` feature,
//! for the tests of a crate above it (the applications' session file reads
//! the same document), so a fixture is written once rather than per suite.

use crate::{
    Beats, Body, Document, Grouping, Lifetime, Member, Node, NodeId, Opaque, Range, SourceId,
    SourceRef,
};

/// A source reference to `id`, its first 48 000 frames.
pub fn source_ref(id: u64, generation: u64, lifetime: Lifetime) -> SourceRef {
    SourceRef {
        source: SourceId(id),
        lifetime,
        generation,
        range: Some(Range {
            start: 0,
            end: 48_000,
        }),
    }
}

/// `node` placed at `offset`, with no duration of its own.
pub fn placed(offset: Beats, node: Node) -> Member {
    Member {
        offset,
        dur: None,
        node,
    }
}

/// A take: a vector node playing source `source` through a `playbuf`.
pub fn take(id: u64, source: u64) -> Node {
    Node::new(
        NodeId(id),
        Body::Vector {
            source: source_ref(source, 0, Lifetime::External),
            config: Opaque(serde_json::json!({"instrument": "playbuf"})),
        },
    )
}

/// A document with samples, a generator holding its last rendered result,
/// and a plain clang -- one of everything the format has to carry.
pub fn a_document() -> Document {
    let rendered = Node {
        id: NodeId(20),
        name: None,
        onset: None,
        duration: Some(4.0),
        resident: false,
        body: Body::Sequence {
            config: Opaque::none(),
            members: vec![
                placed(
                    0.0,
                    Node::new(
                        NodeId(21),
                        Body::Clang {
                            config: Opaque(serde_json::json!({"midinote": 60})),
                            fires: None,
                        },
                    ),
                ),
                placed(
                    1.0,
                    Node::new(
                        NodeId(22),
                        Body::Clang {
                            config: Opaque(serde_json::json!({"midinote": 64})),
                            fires: None,
                        },
                    ),
                ),
            ],
        },
    };
    Document::new(Node::new(
        NodeId(1),
        Body::Aggregate {
            grouping: Grouping::Concrete,
            members: vec![
                placed(0.0, take(2, 100)),
                placed(
                    4.0,
                    Node::new(
                        NodeId(3),
                        Body::Generator {
                            config: Opaque(serde_json::json!({
                                "kind": "pbind",
                                "ref": "melody",
                                "seed": 7
                            })),
                            rendered: Some(Box::new(rendered)),
                        },
                    ),
                ),
            ],
            config: Opaque::none(),
        },
    ))
}
