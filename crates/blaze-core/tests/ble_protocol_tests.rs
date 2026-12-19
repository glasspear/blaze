use blaze_core::transport::ble_protocol::{
    decode_response, encode_delete, encode_digest, encode_listdir, encode_mkdir, encode_move,
    encode_read, encode_read_pacing, encode_write, encode_write_data, normalize_watch_path,
    FtsResponse, ReadAssembler, WriteWindowTracker, CMD_DELETE, CMD_DELETE_STATUS, CMD_DIGEST,
    CMD_DIGEST_STATUS, CMD_LISTDIR, CMD_LISTDIR_ENTRY, CMD_MKDIR, CMD_MKDIR_STATUS, CMD_MOVE,
    CMD_MOVE_STATUS, CMD_READ, CMD_READ_DATA, CMD_READ_PACING, CMD_WRITE, CMD_WRITE_DATA,
    CMD_WRITE_PACING, STATUS_OK,
};

#[test]
fn path_normalization_rejects_traversal() {
    assert_eq!(normalize_watch_path(":/Workouts/").unwrap(), "/Workouts");
    assert_eq!(
        normalize_watch_path("Apps/Running").unwrap(),
        "/Apps/Running"
    );
    assert_eq!(normalize_watch_path("/").unwrap(), "/");
    assert!(normalize_watch_path("/Apps/../Secrets").is_err());
}

#[test]
fn encodes_all_fts_commands_with_exact_layout() {
    let r = encode_read("/a.fit", 10, 4096);
    assert_eq!(r[0], CMD_READ);
    assert_eq!(u16::from_le_bytes([r[2], r[3]]), 6);
    assert_eq!(u32::from_le_bytes([r[4], r[5], r[6], r[7]]), 10);
    assert_eq!(u32::from_le_bytes([r[8], r[9], r[10], r[11]]), 4096);
    assert_eq!(&r[12..], b"/a.fit");

    let rp = encode_read_pacing(256, 4096);
    assert_eq!(rp[0], CMD_READ_PACING);
    assert_eq!(rp[1], STATUS_OK);
    assert_eq!(u32::from_le_bytes([rp[4], rp[5], rp[6], rp[7]]), 256);
    assert_eq!(u32::from_le_bytes([rp[8], rp[9], rp[10], rp[11]]), 4096);

    let w = encode_write("/b.fit", 0, 123_456_789, 1024);
    assert_eq!(w[0], CMD_WRITE);
    assert_eq!(u16::from_le_bytes([w[2], w[3]]), 6);
    assert_eq!(u32::from_le_bytes([w[4], w[5], w[6], w[7]]), 0);
    assert_eq!(
        u64::from_le_bytes(w[8..16].try_into().unwrap()),
        123_456_789
    );
    assert_eq!(u32::from_le_bytes([w[16], w[17], w[18], w[19]]), 1024);
    assert_eq!(&w[20..], b"/b.fit");

    let wd = encode_write_data(180, b"hello");
    assert_eq!(wd[0], CMD_WRITE_DATA);
    assert_eq!(u32::from_le_bytes([wd[4], wd[5], wd[6], wd[7]]), 180);
    assert_eq!(u32::from_le_bytes([wd[8], wd[9], wd[10], wd[11]]), 5);
    assert_eq!(&wd[12..], b"hello");

    let del = encode_delete("/x");
    assert_eq!(del[0], CMD_DELETE);
    assert_eq!(&del[4..], b"/x");

    let mk = encode_mkdir("/dir", 999);
    assert_eq!(mk[0], CMD_MKDIR);
    assert_eq!(u64::from_le_bytes(mk[8..16].try_into().unwrap()), 999);
    assert_eq!(&mk[16..], b"/dir");

    let ls = encode_listdir("/Apps");
    assert_eq!(ls[0], CMD_LISTDIR);
    assert_eq!(&ls[4..], b"/Apps");

    let mv = encode_move("/old", "/new");
    assert_eq!(mv[0], CMD_MOVE);
    assert_eq!(u16::from_le_bytes([mv[2], mv[3]]), 4);
    assert_eq!(u16::from_le_bytes([mv[4], mv[5]]), 4);
    assert_eq!(&mv[6..], b"/old\0/new");

    let dg = encode_digest("/d.fit");
    assert_eq!(dg[0], CMD_DIGEST);
    assert_eq!(&dg[4..], b"/d.fit");
}

#[test]
fn decodes_all_fts_responses_safely() {
    let mut rd = vec![CMD_READ_DATA, STATUS_OK, 0, 0];
    rd.extend_from_slice(&4u32.to_le_bytes());
    rd.extend_from_slice(&10u32.to_le_bytes());
    rd.extend_from_slice(&99u32.to_le_bytes()); // larger than remaining bytes — must clamp!
    rd.extend_from_slice(b"abc");
    assert_eq!(
        decode_response(&rd).unwrap(),
        FtsResponse::ReadData {
            status: STATUS_OK,
            chunk_offset: 4,
            total_length: 10,
            data: b"abc".to_vec(),
        }
    );

    let mut wp = vec![CMD_WRITE_PACING, STATUS_OK, 0, 0];
    wp.extend_from_slice(&100u32.to_le_bytes());
    wp.extend_from_slice(&555u64.to_le_bytes());
    wp.extend_from_slice(&900u32.to_le_bytes());
    assert_eq!(
        decode_response(&wp).unwrap(),
        FtsResponse::WritePacing {
            status: STATUS_OK,
            offset: 100,
            truncated_time: 555,
            free_space: 900,
        }
    );

    assert_eq!(
        decode_response(&[CMD_DELETE_STATUS, STATUS_OK]).unwrap(),
        FtsResponse::DeleteStatus { status: STATUS_OK }
    );
    assert_eq!(
        decode_response(&[CMD_MOVE_STATUS, STATUS_OK]).unwrap(),
        FtsResponse::MoveStatus { status: STATUS_OK }
    );

    let mut mk = vec![CMD_MKDIR_STATUS, STATUS_OK, 0, 0, 0, 0, 0, 0];
    mk.extend_from_slice(&777u64.to_le_bytes());
    assert_eq!(
        decode_response(&mk).unwrap(),
        FtsResponse::MkdirStatus {
            status: STATUS_OK,
            truncated_time: 777
        }
    );

    let mut ls = vec![CMD_LISTDIR_ENTRY, STATUS_OK];
    ls.extend_from_slice(&5u16.to_le_bytes());
    ls.extend_from_slice(&0u32.to_le_bytes());
    ls.extend_from_slice(&1u32.to_le_bytes());
    ls.extend_from_slice(&1u32.to_le_bytes()); // dir flag
    ls.extend_from_slice(&42u64.to_le_bytes());
    ls.extend_from_slice(&0u32.to_le_bytes());
    ls.extend_from_slice(b"Track");
    assert_eq!(
        decode_response(&ls).unwrap(),
        FtsResponse::ListDirEntry {
            status: STATUS_OK,
            entry_number: 0,
            total_entries: 1,
            is_dir: true,
            modified_ns: 42,
            file_size: 0,
            name: "Track".into(),
        }
    );

    let mut dg = vec![CMD_DIGEST_STATUS, STATUS_OK, 0, 0];
    dg.extend_from_slice(&2048u32.to_le_bytes());
    dg.extend_from_slice(&0xDEADBEEFu32.to_le_bytes());
    assert_eq!(
        decode_response(&dg).unwrap(),
        FtsResponse::DigestStatus {
            status: STATUS_OK,
            file_size: 2048,
            crc32: 0xDEADBEEF,
        }
    );
}

#[test]
fn read_assembler_handles_out_of_order_and_dropped_chunk() {
    let mut asm = ReadAssembler::new();
    asm.push(0, 9, b"abc".to_vec());
    asm.push(6, 9, b"ghi".to_vec()); // middle chunk [3..6) dropped!
    assert_eq!(asm.contiguous_end(), 3);
    assert!(!asm.is_complete());

    // Re-requested missing chunk arrives
    asm.push(3, 9, b"def".to_vec());
    assert_eq!(asm.contiguous_end(), 9);
    assert!(asm.is_complete());
    assert_eq!(asm.into_bytes(), b"abcdefghi");
}

#[test]
fn write_window_tracker_v4_and_v5_rewind() {
    let data = vec![1u8; 5000];

    // v4 stop-and-wait: only 1 chunk (180B) allowed in flight
    let mut v4 = WriteWindowTracker::new(data.len(), 4);
    let (off0, c0) = v4.next_chunk(&data, 180).unwrap();
    assert_eq!(off0, 0);
    assert_eq!(c0.len(), 180);
    assert!(v4.next_chunk(&data, 180).is_none());
    v4.on_ack((data.len() - 180) as u32);
    assert_eq!(v4.bytes_acked(), 180);
    assert!(v4.can_send());

    // v5 windowed (2048B) + go-back-N rewind on stall
    let mut v5 = WriteWindowTracker::new(data.len(), 5);
    let mut sent_chunks = 0;
    while v5.next_chunk(&data, 180).is_some() {
        sent_chunks += 1;
    }
    assert!(sent_chunks >= 10);
    assert_eq!(v5.bytes_sent(), 2048);

    v5.on_ack((data.len() - 360) as u32);
    assert_eq!(v5.bytes_acked(), 360);
    v5.rewind(); // stall -> rewind bytes_sent to bytes_acked
    assert_eq!(v5.bytes_sent(), 360);

    let (retry_off, _) = v5.next_chunk(&data, 180).unwrap();
    assert_eq!(retry_off, 360);

    v5.on_ack(0);
    assert!(v5.is_done());
}
