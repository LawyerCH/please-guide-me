use crate::commands::recording_engine::recording_channels;
use crate::commands::recording_finalize::cleanup_finalization_files;
use crate::commands::{recording_encoder_error_notice, recording_start_error_notice};
use crate::core::policy::RecordingOptions;
use std::sync::mpsc::TrySendError;

#[test]
fn recording_notice_keeps_unknown_native_details_private() {
    assert_eq!(
        recording_start_error_notice("native failure at /private/test.mp4", false),
        "Could not start screen recording."
    );
}

#[test]
fn recording_notice_exposes_only_known_device_and_display_recovery() {
    assert_eq!(recording_start_error_notice("No system-audio output device is available.", false), "No system-audio output device is available.");
    assert_eq!(recording_start_error_notice("No microphone input device is available.", false), "No microphone input device is available.");
    assert_eq!(recording_start_error_notice("The selected display is ambiguous. Select it again.", false), "The selected display is no longer available. Start a new capture.");
    assert!(recording_start_error_notice("The selected display is ambiguous. Select it again.", true).contains("Stop and save"));
}

#[test]
fn recording_notice_preserves_missing_selected_input_recovery() {
    let message = crate::microphone::devices::SELECTED_UNAVAILABLE;
    let wrapped = format!("starting input: {message}");
    for resuming in [false, true] {
        assert_eq!(recording_start_error_notice(&wrapped, resuming), message);
    }
    assert_eq!(recording_encoder_error_notice(&wrapped), message);
    assert_eq!(recording_encoder_error_notice("private native failure"), "Could not start the video encoder.");
}

#[cfg(target_os = "macos")]
#[test]
fn recording_notice_preserves_display_recovery_guidance() {
    for message in [
        "The selected display geometry changed. Start a new capture before recording.",
        "The selected display is no longer available. Start a new capture.",
    ] {
        assert_eq!(recording_start_error_notice(message, false), message);
        assert_eq!(
            recording_start_error_notice(message, true),
            "The selected display changed or is no longer available. Stop and save the paused recording, then start a new capture."
        );
    }
}

#[test]
fn raw_video_frame_queue_has_a_hard_capacity() {
    let (senders, _receivers) = recording_channels(RecordingOptions::default());
    for _ in 0..crate::capture::VIDEO_FRAME_QUEUE_CAPACITY {
        senders.video.try_send(vec![0]).unwrap();
    }
    assert!(matches!(
        senders.video.try_send(vec![1]),
        Err(TrySendError::Full(_))
    ));
}

#[test]
fn failed_recording_import_retains_completed_segments_for_recovery() {
    let directory = tempfile::tempdir().unwrap();
    let segment = directory.path().join("completed.mp4");
    let merged = directory.path().join("merged.mp4");
    std::fs::write(&segment, b"completed segment").unwrap();
    std::fs::write(&merged, b"failed merged output").unwrap();

    cleanup_finalization_files(std::slice::from_ref(&segment), &merged, true, false);

    assert!(segment.exists(), "valid completed segment must be retained");
    assert!(merged.exists(), "a completed merge remains recoverable");

    cleanup_finalization_files(std::slice::from_ref(&segment), &merged, true, true);
    assert!(
        !segment.exists(),
        "durably retained segments may be removed"
    );
    assert!(
        !merged.exists(),
        "the durable copy replaces the merged temp"
    );
}

#[test]
fn failed_merge_removes_only_its_partial_output() {
    let directory = tempfile::tempdir().unwrap();
    let segment = directory.path().join("completed.mp4");
    let merged = directory.path().join("partial-merge.mp4");
    std::fs::write(&segment, b"completed segment").unwrap();
    std::fs::write(&merged, b"partial merge").unwrap();

    cleanup_finalization_files(std::slice::from_ref(&segment), &merged, false, false);

    assert!(segment.exists());
    assert!(!merged.exists());
}
