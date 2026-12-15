//! Minimal Merkle-Patricia-Trie inclusion verification for EVM receipts.
//!
//! The receipts trie is keyed by `keccak(rlp(transaction_index))` and each node
//! is RLP-encoded. A proof is the list of nodes along the path from the root to
//! the receipt. Verifying it means walking that path, not merely hashing the
//! first node: without the walk a caller can present a root-consistent node
//! that says nothing about any receipt.

use sha3::{Digest, Keccak256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MptError {
    EmptyProof,
    MalformedRlp(&'static str),
    RootMismatch,
    NodeHashMismatch,
    MissingNode,
    PathTooLong,
    PathMismatch,
    ValueMissing,
    MalformedCompactPath,
}

impl std::fmt::Display for MptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyProof => write!(f, "proof contains no nodes"),
            Self::MalformedRlp(reason) => write!(f, "malformed RLP: {reason}"),
            Self::RootMismatch => write!(f, "first proof node does not hash to the root"),
            Self::NodeHashMismatch => write!(f, "child node does not hash to its parent reference"),
            Self::MissingNode => write!(f, "proof ends before the value is reached"),
            Self::PathTooLong => write!(f, "key exhausted inside a branch node"),
            Self::PathMismatch => write!(f, "node path does not match the key"),
            Self::ValueMissing => write!(f, "branch node has no value at the key"),
            Self::MalformedCompactPath => write!(f, "malformed compact path encoding"),
        }
    }
}

impl std::error::Error for MptError {}

/// Decoded RLP item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rlp<'a> {
    Bytes(&'a [u8]),
    List(Vec<Rlp<'a>>),
}

impl<'a> Rlp<'a> {
    fn as_bytes(&self) -> Option<&'a [u8]> {
        match self {
            Rlp::Bytes(bytes) => Some(bytes),
            Rlp::List(_) => None,
        }
    }
}

fn take_length(input: &[u8], offset: usize, length_of_length: usize) -> Result<usize, MptError> {
    let end = offset + length_of_length;
    if end > input.len() || length_of_length > 8 {
        return Err(MptError::MalformedRlp("length prefix out of range"));
    }
    let mut length = 0usize;
    for byte in &input[offset..end] {
        length = length
            .checked_mul(256)
            .and_then(|value| value.checked_add(*byte as usize))
            .ok_or(MptError::MalformedRlp("length overflow"))?;
    }
    Ok(length)
}

/// Decode one RLP item, returning it and the number of bytes consumed.
pub fn decode_item(input: &[u8]) -> Result<(Rlp<'_>, usize), MptError> {
    let Some(&prefix) = input.first() else {
        return Err(MptError::MalformedRlp("empty input"));
    };

    if prefix < 0x80 {
        return Ok((Rlp::Bytes(&input[..1]), 1));
    }

    if prefix <= 0xb7 {
        let length = (prefix - 0x80) as usize;
        if 1 + length > input.len() {
            return Err(MptError::MalformedRlp("string length out of range"));
        }
        return Ok((Rlp::Bytes(&input[1..1 + length]), 1 + length));
    }

    if prefix <= 0xbf {
        let length_of_length = (prefix - 0xb7) as usize;
        let length = take_length(input, 1, length_of_length)?;
        let start = 1 + length_of_length;
        if start + length > input.len() {
            return Err(MptError::MalformedRlp("long string out of range"));
        }
        return Ok((Rlp::Bytes(&input[start..start + length]), start + length));
    }

    let (payload_start, payload_length) = if prefix <= 0xf7 {
        (1, (prefix - 0xc0) as usize)
    } else {
        let length_of_length = (prefix - 0xf7) as usize;
        let length = take_length(input, 1, length_of_length)?;
        (1 + length_of_length, length)
    };

    if payload_start + payload_length > input.len() {
        return Err(MptError::MalformedRlp("list out of range"));
    }

    let payload = &input[payload_start..payload_start + payload_length];
    let mut items = Vec::new();
    let mut cursor = 0usize;
    while cursor < payload.len() {
        let (item, consumed) = decode_item(&payload[cursor..])?;
        if consumed == 0 {
            return Err(MptError::MalformedRlp("zero-length item"));
        }
        items.push(item);
        cursor += consumed;
    }

    Ok((Rlp::List(items), payload_start + payload_length))
}

fn encode_length(offset: u8, length: usize) -> Vec<u8> {
    if length <= 55 {
        vec![offset + length as u8]
    } else {
        let mut encoded = length.to_be_bytes().to_vec();
        while encoded.first() == Some(&0) {
            encoded.remove(0);
        }
        let mut out = vec![offset + 55 + encoded.len() as u8];
        out.append(&mut encoded);
        out
    }
}

/// Encode a byte string.
pub fn encode_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 {
        return vec![bytes[0]];
    }
    let mut out = encode_length(0x80, bytes.len());
    out.extend_from_slice(bytes);
    out
}

/// Encode a list of already-encoded items.
pub fn encode_list(encoded_items: &[Vec<u8>]) -> Vec<u8> {
    let payload: Vec<u8> = encoded_items.concat();
    let mut out = encode_length(0xc0, payload.len());
    out.extend_from_slice(&payload);
    out
}

/// RLP encoding of an unsigned integer with no leading zeros.
pub fn encode_u64(value: u64) -> Vec<u8> {
    if value == 0 {
        return vec![0x80];
    }
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|byte| *byte != 0).unwrap_or(7);
    encode_bytes(&bytes[first..])
}

fn keccak(bytes: &[u8]) -> [u8; 32] {
    Keccak256::digest(bytes).into()
}

fn to_nibbles(bytes: &[u8]) -> Vec<u8> {
    let mut nibbles = Vec::with_capacity(bytes.len() * 2);
    for byte in bytes {
        nibbles.push(byte >> 4);
        nibbles.push(byte & 0x0f);
    }
    nibbles
}

/// Decode the compact ("hex-prefix") path of a leaf or extension node.
fn decode_compact(encoded: &[u8]) -> Result<(bool, Vec<u8>), MptError> {
    let Some(&first) = encoded.first() else {
        return Err(MptError::MalformedCompactPath);
    };
    let is_leaf = first & 0x20 != 0;
    let is_odd = first & 0x10 != 0;
    let mut nibbles = Vec::new();
    if is_odd {
        nibbles.push(first & 0x0f);
    } else if first & 0x0f != 0 {
        return Err(MptError::MalformedCompactPath);
    }
    for byte in &encoded[1..] {
        nibbles.push(byte >> 4);
        nibbles.push(byte & 0x0f);
    }
    Ok((is_leaf, nibbles))
}

/// Resolve a child reference into owned node bytes: a 32-byte reference is a
/// hash into the proof, anything shorter is embedded in the parent (and so is
/// already authenticated by the parent hash).
fn resolve_child(
    reference: &[u8],
    nodes: &[Vec<u8>],
    cursor: &mut usize,
) -> Result<Vec<u8>, MptError> {
    if reference.len() == 32 {
        *cursor += 1;
        let node = nodes.get(*cursor).ok_or(MptError::MissingNode)?;
        if keccak(node).as_slice() != reference {
            return Err(MptError::NodeHashMismatch);
        }
        Ok(node.clone())
    } else {
        Ok(reference.to_vec())
    }
}

fn walk(
    node: &[u8],
    key_nibbles: &[u8],
    position: usize,
    nodes: &[Vec<u8>],
    cursor: &mut usize,
) -> Result<Vec<u8>, MptError> {
    let (item, _) = decode_item(node)?;
    let Rlp::List(items) = item else {
        return Err(MptError::MalformedRlp("node is not a list"));
    };

    match items.len() {
        // Branch: one child per nibble plus a value slot.
        17 => {
            if position >= key_nibbles.len() {
                return Err(MptError::PathTooLong);
            }
            let child = items[key_nibbles[position] as usize]
                .as_bytes()
                .ok_or(MptError::MalformedRlp("branch child is not a string"))?;
            let next_position = position + 1;
            if next_position == key_nibbles.len() {
                let value = items[16]
                    .as_bytes()
                    .ok_or(MptError::MalformedRlp("branch value is not a string"))?;
                if value.is_empty() {
                    return Err(MptError::ValueMissing);
                }
                return Ok(value.to_vec());
            }
            if child.is_empty() {
                return Err(MptError::PathMismatch);
            }
            let next = resolve_child(child, nodes, cursor)?;
            walk(&next, key_nibbles, next_position, nodes, cursor)
        }
        // Leaf (value at the end of the path) or extension (path prefix).
        2 => {
            let path = items[0]
                .as_bytes()
                .ok_or(MptError::MalformedRlp("node path is not a string"))?;
            let (is_leaf, path_nibbles) = decode_compact(path)?;
            if key_nibbles.len() < position + path_nibbles.len() {
                return Err(MptError::PathMismatch);
            }
            if key_nibbles[position..position + path_nibbles.len()] != path_nibbles[..] {
                return Err(MptError::PathMismatch);
            }
            let next_position = position + path_nibbles.len();
            if is_leaf {
                if next_position != key_nibbles.len() {
                    return Err(MptError::PathMismatch);
                }
                let value = items[1]
                    .as_bytes()
                    .ok_or(MptError::MalformedRlp("leaf value is not a string"))?;
                return Ok(value.to_vec());
            }
            let child = items[1]
                .as_bytes()
                .ok_or(MptError::MalformedRlp("extension child is not a string"))?;
            let next = resolve_child(child, nodes, cursor)?;
            walk(&next, key_nibbles, next_position, nodes, cursor)
        }
        _ => Err(MptError::MalformedRlp("node has neither 2 nor 17 items")),
    }
}

/// Verify that `nodes` proves the value stored at `key` under `root`.
///
/// Returns the raw value bytes (the RLP-encoded receipt).
pub fn verify_inclusion(
    root: &[u8; 32],
    key: &[u8],
    nodes: &[Vec<u8>],
) -> Result<Vec<u8>, MptError> {
    let root_node = nodes.first().ok_or(MptError::EmptyProof)?;
    if keccak(root_node).as_slice() != root {
        return Err(MptError::RootMismatch);
    }

    let mut cursor = 0usize;
    walk(root_node, &to_nibbles(key), 0, nodes, &mut cursor)
}

/// Verify that a receipts-trie proof yields a well-formed receipt at
/// `transaction_index`.
///
/// Returns the receipt's RLP bytes.
pub fn verify_receipt_proof(
    receipt_root: &[u8; 32],
    transaction_index: u64,
    nodes: &[Vec<u8>],
) -> Result<Vec<u8>, MptError> {
    let key = keccak(&encode_u64(transaction_index));
    let receipt = verify_inclusion(receipt_root, &key, nodes)?;

    let (item, consumed) = decode_item(&receipt)?;
    if consumed != receipt.len() {
        return Err(MptError::MalformedRlp("trailing bytes after receipt"));
    }
    let Rlp::List(fields) = item else {
        return Err(MptError::MalformedRlp("receipt is not a list"));
    };
    if fields.len() != 4 {
        return Err(MptError::MalformedRlp("receipt must have four fields"));
    }
    // Post-Byzantium receipts start with a status byte (0x01) or 0x80 for
    // failure; pre-Byzantium receipts start with a 32-byte state root. Anything
    // else is not a receipt.
    let status = fields[0]
        .as_bytes()
        .ok_or(MptError::MalformedRlp("receipt status is not a string"))?;
    if !(status == [0x01] || status.is_empty() || status.len() == 32) {
        return Err(MptError::MalformedRlp(
            "receipt status is neither 0/1 nor a root",
        ));
    }

    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt_bytes(status: u8) -> Vec<u8> {
        encode_list(&[
            if status == 0 {
                encode_bytes(&[])
            } else {
                encode_bytes(&[status])
            },
            encode_u64(21_000),
            encode_bytes(&[0u8; 256]),
            encode_list(&[]),
        ])
    }

    /// Build the proof for a trie whose root is a branch with a single leaf
    /// child, so the walk has to descend one level.
    fn branch_and_leaf_proof(index: u64, status: u8) -> ([u8; 32], Vec<Vec<u8>>) {
        let key = keccak(&encode_u64(index));
        let nibbles = to_nibbles(&key);

        let remaining = &nibbles[1..];
        let mut compact = Vec::with_capacity(1 + remaining.len().div_ceil(2));
        let odd = remaining.len() % 2 == 1;
        if odd {
            compact.push(0x30 | remaining[0]);
            for pair in remaining[1..].chunks(2) {
                compact.push((pair[0] << 4) | pair[1]);
            }
        } else {
            compact.push(0x20);
            for pair in remaining.chunks(2) {
                compact.push((pair[0] << 4) | pair[1]);
            }
        }

        let leaf = encode_list(&[encode_bytes(&compact), encode_bytes(&receipt_bytes(status))]);
        let leaf_hash = keccak(&leaf);

        let mut branch_items = vec![encode_bytes(&[]); 17];
        branch_items[nibbles[0] as usize] = encode_bytes(&leaf_hash);
        let branch = encode_list(&branch_items);

        (keccak(&branch), vec![branch, leaf])
    }

    #[test]
    fn accepts_a_real_branch_and_leaf_proof() {
        let (root, nodes) = branch_and_leaf_proof(3, 1);
        let receipt = verify_receipt_proof(&root, 3, &nodes).unwrap();
        assert_eq!(receipt, receipt_bytes(1));
    }

    #[test]
    fn rejects_a_receipt_at_another_index() {
        let (root, nodes) = branch_and_leaf_proof(3, 1);
        assert_eq!(
            verify_receipt_proof(&root, 4, &nodes),
            Err(MptError::PathMismatch)
        );
    }

    #[test]
    fn rejects_a_root_that_does_not_match_the_first_node() {
        let (_, nodes) = branch_and_leaf_proof(3, 1);
        let wrong_root = [0x11u8; 32];
        assert_eq!(
            verify_receipt_proof(&wrong_root, 3, &nodes),
            Err(MptError::RootMismatch)
        );
    }

    #[test]
    fn rejects_a_tampered_child_node() {
        let (root, mut nodes) = branch_and_leaf_proof(3, 1);
        let tampered = encode_list(&[encode_bytes(&[0x20]), encode_bytes(&receipt_bytes(0))]);
        nodes[1] = tampered;
        assert_eq!(
            verify_receipt_proof(&root, 3, &nodes),
            Err(MptError::NodeHashMismatch)
        );
    }

    #[test]
    fn rejects_a_truncated_proof() {
        let (root, nodes) = branch_and_leaf_proof(3, 1);
        assert_eq!(
            verify_receipt_proof(&root, 3, &nodes[..1]),
            Err(MptError::MissingNode)
        );
    }

    #[test]
    fn rejects_an_empty_proof() {
        assert_eq!(
            verify_receipt_proof(&[0u8; 32], 0, &[]),
            Err(MptError::EmptyProof)
        );
    }

    #[test]
    fn rlp_round_trips_through_the_decoder() {
        let encoded = encode_list(&[encode_bytes(b"abc"), encode_u64(1024)]);
        let (item, consumed) = decode_item(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        let Rlp::List(items) = item else {
            panic!("expected a list");
        };
        assert_eq!(items[0], Rlp::Bytes(b"abc"));
        assert_eq!(items[1], Rlp::Bytes(&[0x04, 0x00]));
    }

    #[test]
    fn compact_paths_decode_leaf_and_extension_flags() {
        assert_eq!(
            decode_compact(&[0x20, 0xab]).unwrap(),
            (true, vec![0xa, 0xb])
        );
        assert_eq!(
            decode_compact(&[0x3f, 0xab]).unwrap(),
            (true, vec![0xf, 0xa, 0xb])
        );
        assert_eq!(
            decode_compact(&[0x00, 0xab]).unwrap(),
            (false, vec![0xa, 0xb])
        );
        assert_eq!(
            decode_compact(&[0x1f, 0xab]).unwrap(),
            (false, vec![0xf, 0xa, 0xb])
        );
        assert!(decode_compact(&[]).is_err());
        assert!(decode_compact(&[0x01, 0xab]).is_err());
    }
}
