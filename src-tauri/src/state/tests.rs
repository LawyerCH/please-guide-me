    use super::{
        mark_error_seen, toast_position, urlencode, ActiveRecording, CaptureFlow,
        CaptureScheduleGate, CaptureSession, CaptureStartGate, GifQuality, RecordingConfiguration,
        RecordingFlow, RecordingSaveJobDto, RecordingSaveJobs,
    };
    use crate::capture::CapturedDisplay;
    use crate::core::geometry::Rect;
    use crate::core::policy::RecordingOptions;

    #[test]
    fn preference_save_creates_the_configuration_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new-config/recording-options.json");
        let options = RecordingOptions {
            captures_system_audio: true,
            microphone_device_id: Some("test-device".into()),
            ..Default::default()
        };
        super::save_preference_at(&path, &options).unwrap();
        let saved: RecordingOptions =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(saved.captures_system_audio);
        assert_eq!(saved.microphone_device_id.as_deref(), Some("test-device"));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn preference_replacement_preserves_complete_values_with_an_open_reader() {
        use std::io::Read;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("language.json");
        super::save_preference_at(&path, "zh-Hans").unwrap();
        let mut reader = std::fs::File::open(&path).unwrap();
        let replacement = super::save_preference_at(&path, "en");
        #[cfg(not(target_os = "windows"))]
        assert!(replacement.is_ok(), "{replacement:?}");
        #[cfg(target_os = "windows")]
        if let Err(error) = &replacement {
            // Windows can deny replacing an open destination. Only explicit
            // access/sharing/lock conflicts are allowed, never arbitrary I/O.
            assert!(matches!(error.raw_os_error(), Some(5 | 32 | 33)), "{error}");
        }
        let mut previous = String::new();
        reader.read_to_string(&mut previous).unwrap();
        assert_eq!(serde_json::from_str::<String>(&previous).unwrap(), "zh-Hans");
        if replacement.is_err() {
            assert_eq!(
                serde_json::from_slice::<String>(&std::fs::read(&path).unwrap()).unwrap(),
                "zh-Hans"
            );
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        drop(reader);
        if replacement.is_err() {
            // A rejected replacement keeps the old value and staging clean;
            // retrying after the reader closes must publish the whole new value.
            super::save_preference_at(&path, "en").unwrap();
        }
        assert_eq!(
            serde_json::from_slice::<String>(&std::fs::read(&path).unwrap()).unwrap(),
            "en"
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_preference_serialization_preserves_saved_bytes_and_cleans_staging() {
        struct FailingPreference;
        impl serde::Serialize for FailingPreference {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeSeq;
                let mut fields = serializer.serialize_seq(Some(2))?;
                fields.serialize_element("partial value")?;
                Err(serde::ser::Error::custom("injected serialization failure"))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("annotation-appearance.json");
        let original = br#"{"penWidth":12}"#;
        std::fs::write(&path, original).unwrap();
        assert!(super::save_preference_at(&path, &FailingPreference).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_preference_replacement_reports_error_and_cleans_staging() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("language.json");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("existing"), b"preserve").unwrap();
        assert!(super::save_preference_at(&path, "en").is_err());
        assert_eq!(std::fs::read(path.join("existing")).unwrap(), b"preserve");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    fn save_job(id: &str, created_at: &str) -> RecordingSaveJobDto {
        RecordingSaveJobDto {
            id: id.into(),
            kind: "video".into(),
            created_at: created_at.into(),
            duration: Some(120.0),
            pixel_width: 1920,
            pixel_height: 1080,
        }
    }

    #[test]
    fn recording_save_remains_visible_after_live_session_returns_to_idle() {
        let mut jobs = RecordingSaveJobs::default();
        jobs.begin(save_job("long-video", "2026-10-02T01:00:00Z"));
        let mut recording = RecordingFlow {
            is_finalizing: true,
            ..Default::default()
        };
        let _ = recording.take_and_reset();
        assert!(!recording.is_finalizing);
        assert!(jobs.is_active(), "relaunch must wait for the background save");
        assert_eq!(jobs.snapshot()[0].id, "long-video");
        jobs.finish("long-video");
        assert!(!jobs.is_active());
    }

    #[test]
    fn finishing_an_old_save_keeps_the_newer_background_job() {
        let mut jobs = RecordingSaveJobs::default();
        jobs.begin(save_job("first", "2026-10-02T01:00:00Z"));
        jobs.begin(save_job("second", "2026-10-02T01:01:00Z"));
        assert_eq!(jobs.snapshot().iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), vec!["second", "first"]);
        jobs.finish("first");
        jobs.finish("first"); // A duplicate/stale completion cannot clear another save.
        assert_eq!(jobs.snapshot()[0].id, "second");
        jobs.finish("second");
        assert!(jobs.snapshot().is_empty());
    }

    #[test]
    fn urlencode_escapes_spaces_and_keeps_words() {
        assert_eq!(urlencode("Copied to Clipboard"), "Copied%20to%20Clipboard");
        assert_eq!(urlencode("checkmark.circle.fill"), "checkmark.circle.fill");
        assert_eq!(urlencode("Recording Saved"), "Recording%20Saved");
        assert_eq!(urlencode("a/b c"), "a%2Fb%20c");
    }

    #[test]
    fn toast_position_is_top_centered_on_screen() {
        // Retina 3024×1964 @2x: the 360pt toast is 720 physical pixels wide.
        let position = toast_position(
            tauri::PhysicalPosition::new(0, 48),
            tauri::PhysicalSize::new(3024, 1916),
            2.0,
        );
        assert_eq!(position.x, (3024 - 720) / 2);
        assert_eq!(position.y, 48 + 40);

        // A secondary display to the left keeps its negative desktop origin.
        let position = toast_position(
            tauri::PhysicalPosition::new(-1920, 0),
            tauri::PhysicalSize::new(1920, 1040),
            1.0,
        );
        assert_eq!(position.x, -1920 + (1920 - 360) / 2);
        assert_eq!(position.y, 20);

        // Small screens clamp the centering offset instead of moving farther
        // left than the display's own origin.
        let position = toast_position(
            tauri::PhysicalPosition::new(200, 100),
            tauri::PhysicalSize::new(320, 240),
            1.0,
        );
        assert_eq!(position.x, 200);
        assert_eq!(position.y, 120);
    }

    #[test]
    fn duplicate_error_message_is_seen_only_once() {
        // First occurrence surfaces; the identical message must not re-open
        // the banner (the dedupe that stops repeated error prompts).
        assert!(mark_error_seen("Screen Recording is off."));
        assert!(!mark_error_seen("Screen Recording is off."));
        assert!(mark_error_seen("A different error."));
        assert!(!mark_error_seen("A different error."));
    }

    #[test]
    fn capture_start_gate_rejects_overlap_and_reopens_after_drop() {
        let gate = CaptureStartGate::default();
        let permit = gate.try_begin().expect("first capture start must enter");
        assert!(gate.try_begin().is_none());
        drop(permit);
        assert!(gate.try_begin().is_some());
    }

    #[test]
    fn capture_schedule_gate_coalesces_a_cross_thread_burst() {
        let gate = CaptureScheduleGate::default();
        let start = std::sync::Arc::new(std::sync::Barrier::new(17));
        let (sender, receiver) = std::sync::mpsc::channel();
        let workers = (0..16)
            .map(|_| {
                let gate = gate.clone();
                let start = std::sync::Arc::clone(&start);
                let sender = sender.clone();
                std::thread::spawn(move || {
                    start.wait();
                    if let Some(permit) = gate.try_begin() {
                        sender.send(permit).unwrap();
                    }
                })
            })
            .collect::<Vec<_>>();
        drop(sender);
        start.wait();
        for worker in workers {
            worker.join().unwrap();
        }

        // The winner's owned permit remains alive in the channel while every
        // other contender finishes, proving the whole burst was coalesced.
        let permits = receiver.into_iter().collect::<Vec<_>>();
        assert_eq!(permits.len(), 1);
        assert!(gate.try_begin().is_none());
        drop(permits);
        assert!(gate.try_begin().is_some());
    }

    #[test]
    fn final_destroyed_overlay_consumes_capture_session() {
        let capture_id = uuid::Uuid::new_v4();
        let mut flow = CaptureFlow {
            session: Some(CaptureSession {
                capture_id,
                initial_mode: super::CaptureMode::Screenshot,
                display: CapturedDisplay {
                    png_data: vec![1].into(),
                    pixel_width: 1,
                    pixel_height: 1,
                    screen_frame: Rect::new(0.0, 0.0, 1.0, 1.0),
                    window_rects: Vec::new(),
                    display_id: 1,
                    display_identity: None,
                    backing_scale: 1.0,
                },
                source_application: None,
                guide_hint: None,
                return_pid: None,
                was_kiri_frontmost: true,
                hidden_windows: Vec::new(),
                overlay_labels: vec!["overlay-a".into(), "overlay-b".into()],
                annotation: None,
            }),
        };

        let (first_id, ended) = flow.destroy_overlay("overlay-a").unwrap();
        assert_eq!(first_id, capture_id);
        assert!(ended.is_none());
        assert!(flow.session.is_some());
        let (_, ended) = flow.destroy_overlay("overlay-b").unwrap();
        let ended = ended.expect("last overlay must consume the session");
        assert_eq!(ended.capture_id, capture_id);
        assert!(flow.session.is_none());
    }

    #[test]
    fn recording_shortcuts_follow_live_session_not_countdown_or_finalization() {
        let mut flow = RecordingFlow::default();
        assert!(!flow.shortcuts_active());
        flow.is_starting = true;
        assert!(!flow.shortcuts_active());
        flow.is_starting = false;
        flow.is_recording = true;
        assert!(flow.shortcuts_active());
        flow.is_recording = false;
        flow.is_transitioning = true;
        assert!(flow.shortcuts_active(), "keep keys owned through pause/resume transitions");
        flow.is_transitioning = false;
        flow.is_paused = true;
        assert!(flow.shortcuts_active());
        flow.is_paused = false;
        flow.is_finalizing = true;
        assert!(!flow.shortcuts_active());
        flow.take_and_reset();
        assert!(!flow.shortcuts_active());
    }

    #[test]
    fn delayed_recording_action_cannot_mutate_a_replacement_session() {
        let old_session = uuid::Uuid::new_v4();
        let mut flow = RecordingFlow { session_id: old_session, is_recording: true, ..Default::default() };
        assert!(flow.accepts_recording_action(Some(old_session)));
        flow.take_and_reset();
        flow.session_id = uuid::Uuid::new_v4();
        flow.is_starting = true;
        assert!(!flow.accepts_recording_action(Some(old_session)), "old Stop must not cancel a replacement countdown");
        assert!(!flow.accepts_recording_action(Some(flow.session_id)), "global Stop is inactive until recording begins");
        assert!(flow.accepts_recording_action(None), "the explicit Cancel button can still cancel startup");
        flow.is_starting = false;
        flow.is_recording = true;
        assert!(!flow.accepts_recording_action(Some(old_session)));
        assert!(flow.accepts_recording_action(Some(flow.session_id)));
    }

    #[test]
    fn recording_controls_present_once_per_live_session_and_respect_focus_choice() {
        let session_id = uuid::Uuid::new_v4();
        let mut flow = RecordingFlow {
            session_id,
            return_pid: Some(12345),
            configuration: Some(RecordingConfiguration {
                display_id: 7,
                display_identity: None,
                region: Rect::new(10.0, 20.0, 640.0, 360.0),
                screen_frame: Rect::new(0.0, 0.0, 1440.0, 900.0),
                backing_scale: 2.0,
                options: RecordingOptions::default(),
                gif_quality: GifQuality::default(),
            }),
            ..Default::default()
        };
        assert!(!flow.claim_controls_presentation(uuid::Uuid::new_v4()));
        assert!(flow.claim_controls_presentation(session_id));
        assert!(!flow.claim_controls_presentation(session_id));
        assert_eq!(flow.recording_origin_to_restore(Some(std::process::id())), Some(12345));
        assert_eq!(flow.recording_origin_to_restore(Some(45678)), None);
        assert_eq!(flow.recording_origin_to_restore(None), None);
        flow.was_kiri_frontmost = true;
        assert_eq!(flow.recording_origin_to_restore(Some(std::process::id())), None);
        flow.take_and_reset();
        assert!(!flow.controls_presented);
        assert!(!flow.claim_controls_presentation(session_id));
    }

    #[test]
    fn recording_clock_observes_only_unexpected_native_failure_of_its_session() {
        use crate::capture::{CaptureHealth, PlatformRecorder};
        use std::sync::Arc;
        struct Recorder(Arc<CaptureHealth>);
        impl PlatformRecorder for Recorder {
            fn stop(&mut self) -> anyhow::Result<()> {
                self.0.begin_expected_stop();
                Ok(())
            }
            fn unexpected_failure(&self) -> Option<String> {
                self.0.unexpected_failure()
            }
        }
        let health = Arc::new(CaptureHealth::default());
        let id = uuid::Uuid::new_v4();
        let mut flow = RecordingFlow {
            session_id: id, is_recording: true,
            active: Some(ActiveRecording {
                recorder: Some(Box::new(Recorder(health.clone()))),
                encoder: None,
            }),
            ..Default::default()
        };
        assert!(!flow.capture_failed(id));
        health.report_unexpected_stop("capture interrupted".into());
        assert!(flow.capture_failed(id));
        assert!(!flow.capture_failed(uuid::Uuid::new_v4()));
        flow.is_transitioning = true;
        assert!(!flow.capture_failed(id));
        flow.is_transitioning = false;
        flow.is_finalizing = true;
        assert!(!flow.capture_failed(id));
        flow.take_and_reset();
        assert!(!flow.capture_failed(id));
    }

    #[test]
    fn failed_resume_restores_paused_session_without_losing_segments() {
        let segment = std::path::PathBuf::from("existing-segment.mp4");
        let mut flow = RecordingFlow {
            is_paused: false,
            is_transitioning: true,
            segments: vec![segment.clone()],
            elapsed_before_segment: 12.5,
            active: Some(ActiveRecording::default()),
            configuration: Some(RecordingConfiguration {
                display_id: 7,
                display_identity: None,
                region: Rect::new(10.0, 20.0, 640.0, 360.0),
                screen_frame: Rect::new(0.0, 0.0, 1440.0, 900.0),
                backing_scale: 2.0,
                options: RecordingOptions::default(),
                gif_quality: GifQuality::default(),
            }),
            ..Default::default()
        };

        assert!(flow.recover_failed_resume().is_some());
        assert!(flow.is_paused);
        assert!(!flow.is_recording);
        assert!(!flow.is_transitioning);
        assert!(!flow.is_finalizing);
        assert_eq!(flow.segments, vec![segment]);
        assert_eq!(flow.elapsed_before_segment, 12.5);
        assert_eq!(flow.configuration.as_ref().unwrap().display_id, 7);
        assert!(flow.active.is_none());
    }

    #[test]
    fn failed_stop_moves_resources_out_and_returns_to_idle() {
        let segment = std::path::PathBuf::from("partial-segment.mp4");
        let mut flow = RecordingFlow {
            is_finalizing: true,
            segments: vec![segment.clone()],
            active: Some(ActiveRecording::default()),
            configuration: Some(RecordingConfiguration {
                display_id: 9,
                display_identity: None,
                region: Rect::new(0.0, 0.0, 320.0, 240.0),
                screen_frame: Rect::new(0.0, 0.0, 320.0, 240.0),
                backing_scale: 1.0,
                options: RecordingOptions::default(),
                gif_quality: GifQuality::default(),
            }),
            ..Default::default()
        };

        let abandoned = flow.take_and_reset();
        assert!(abandoned.is_finalizing);
        assert_eq!(abandoned.segments, vec![segment]);
        assert!(abandoned.active.is_some());
        assert!(flow.configuration.is_none());
        assert!(flow.segments.is_empty());
        assert!(!flow.is_finalizing);
        assert!(!flow.is_recording);
        assert!(!flow.is_paused);
        assert!(flow.active.is_none());
    }

    #[test]
    fn completed_segments_can_be_transferred_before_failure_cleanup() {
        let first = std::path::PathBuf::from("completed-1.mp4");
        let second = std::path::PathBuf::from("completed-2.mp4");
        let mut flow = RecordingFlow {
            is_transitioning: true,
            segments: vec![first.clone(), second.clone()],
            active: Some(ActiveRecording::default()),
            ..Default::default()
        };

        let recoverable = flow.take_completed_segments();
        let abandoned = flow.take_and_reset();

        assert_eq!(recoverable, vec![first, second]);
        assert!(abandoned.segments.is_empty());
        assert!(abandoned.active.is_some());
    }

    #[test]
    fn cancelled_startup_cannot_attach_to_a_replacement_session() {
        let configuration = RecordingConfiguration {
            display_id: 11,
            display_identity: None,
            region: Rect::new(0.0, 0.0, 640.0, 480.0),
            screen_frame: Rect::new(0.0, 0.0, 640.0, 480.0),
            backing_scale: 1.0,
            options: RecordingOptions::default(),
            gif_quality: GifQuality::default(),
        };
        let mut flow = RecordingFlow {
            is_starting: true,
            configuration: Some(configuration.clone()),
            ..Default::default()
        };

        let cancelled = flow.claim_startup().expect("startup should be claimed");
        assert!(flow.claim_startup().is_none(), "duplicate begin is ignored");
        assert!(flow.take_if_startup_is_current(cancelled).is_some());

        flow.is_starting = true;
        flow.configuration = Some(configuration);
        let replacement = flow
            .claim_startup()
            .expect("replacement startup should be claimed");
        assert_ne!(replacement, cancelled);
        assert!(flow.take_if_startup_is_current(cancelled).is_none());
        assert!(flow.startup_is_current(replacement));
    }

    #[test]
    fn only_current_startup_can_publish_active_resources() {
        let mut flow = RecordingFlow {
            is_starting: true,
            configuration: Some(RecordingConfiguration {
                display_id: 12,
                display_identity: None,
                region: Rect::new(0.0, 0.0, 320.0, 240.0),
                screen_frame: Rect::new(0.0, 0.0, 320.0, 240.0),
                backing_scale: 2.0,
                options: RecordingOptions::default(),
                gif_quality: GifQuality::default(),
            }),
            ..Default::default()
        };
        let current = flow.claim_startup().unwrap();
        let stale = uuid::Uuid::new_v4();

        assert!(flow
            .complete_startup(stale, ActiveRecording::default())
            .is_err());
        assert!(flow.startup_is_current(current));
        assert!(flow
            .complete_startup(current, ActiveRecording::default())
            .is_ok());
        assert!(!flow.is_starting);
        assert!(flow.is_recording);
        assert!(!flow.is_paused);
        assert!(flow.active.is_some());
    }
    #[test]
    fn countdown_messages_are_scoped_to_a_pending_session() {
        let id = uuid::Uuid::new_v4();
        let mut flow = RecordingFlow {
            session_id: id,
            is_starting: true,
            configuration: Some(RecordingConfiguration {
                display_id: 1,
                display_identity: None,
                region: Rect::new(0.0, 0.0, 320.0, 240.0),
                screen_frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                backing_scale: 1.0,
                options: RecordingOptions::default(),
                gif_quality: GifQuality::default(),
            }),
            ..Default::default()
        };
        assert!(flow.pending_start_is_current(id));
        assert!(!flow.pending_start_is_current(uuid::Uuid::new_v4()));
        // Cancellation may abort an in-flight encoder preparation for this session.
        let token = flow.claim_startup().unwrap();
        assert!(flow.pending_start_is_current(id));
        assert!(flow
            .complete_startup(token, ActiveRecording::default())
            .is_ok());
        // A delayed cancel must never discard an active recording.
        assert!(!flow.pending_start_is_current(id));
        flow.take_and_reset();
        assert!(!flow.pending_start_is_current(id));
    }

    #[test]
    fn recording_cleanup_receives_hidden_windows_from_the_capture_session() {
        let mut flow = RecordingFlow {
            hidden_windows: vec!["guide-ball".into(), "guide-card".into()],
            ..Default::default()
        };
        let abandoned = flow.take_and_reset();
        assert_eq!(abandoned.hidden_windows, vec!["guide-ball", "guide-card"]);
        assert!(flow.hidden_windows.is_empty());
    }
