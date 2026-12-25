    use super::*;

    #[test]
    fn startup_diagnostic_retains_native_error_chain_and_failed_stage() {
        let cause = anyhow::anyhow!("Win32 error 87 (HRESULT 0x80070057)")
            .context("Could not exclude scrolling capture controls");
        let failure = StartupFailure::new(StartupStage::RegionExclusion, cause);
        let diagnostic = failure.diagnostic();
        assert!(diagnostic.starts_with("Could not exclude please-guide-me controls from scrolling capture."));
        assert!(diagnostic.contains("stage=exclude-region-window"));
        assert!(diagnostic.contains(
            "Could not exclude scrolling capture controls: Win32 error 87 (HRESULT 0x80070057)"
        ));
        assert_ne!(
            StartupStage::PanelExclusion.label(),
            StartupStage::RegionExclusion.label()
        );

        #[derive(Debug, thiserror::Error)]
        #[error("WebView2 initialization failed")]
        struct NativeWindowFailure(#[source] std::io::Error);
        let failure = StartupFailure::new(
            StartupStage::RegionWindow,
            NativeWindowFailure(std::io::Error::other("HRESULT 0x80004005")),
        );
        assert!(failure
            .diagnostic()
            .contains("WebView2 initialization failed: HRESULT 0x80004005"));
    }

    #[test]
    fn startup_exclusion_errors_distinguish_windows_version_composition_and_api_failure() {
        for stage in [StartupStage::RegionExclusion, StartupStage::PanelExclusion] {
            for message in [
                "Scrolling capture requires Windows 10 version 2004 or later.",
                "Scrolling capture requires desktop composition to exclude its controls.",
            ] {
                let failure = StartupFailure::detail(stage, format!("native policy: {message}"));
                assert_eq!(failure.notice(false), Some(message));
            }
            assert_eq!(
                StartupFailure::detail(stage, "SetWindowDisplayAffinity failed: 0x80070057")
                    .notice(false),
                Some("Could not exclude please-guide-me controls from scrolling capture.")
            );
        }
    }

    #[test]
    fn startup_window_and_stream_failures_produce_action_specific_notices() {
        for stage in [
            StartupStage::OverlayTransition,
            StartupStage::RegionWindow,
            StartupStage::RegionPlacement,
            StartupStage::RegionPointerPassthrough,
            StartupStage::PanelWindow,
            StartupStage::PanelPlacement,
            StartupStage::WindowDispatch,
        ] {
            let failure = StartupFailure::detail(stage, "WebView2 or native window failure");
            assert_eq!(
                failure.notice(false),
                Some("Could not create scrolling capture controls.")
            );
            assert!(failure.diagnostic().contains(stage.label()));
        }
        let failure =
            StartupFailure::detail(StartupStage::CaptureStream, "WGC start failed: 0x80004005");
        assert_eq!(
            failure.notice(false),
            Some("Could not start the scrolling capture stream.")
        );
        assert!(failure.diagnostic().contains("stage=start-capture-stream"));
        assert!(failure.diagnostic().contains("0x80004005"));
    }

    #[test]
    fn startup_retains_existing_selection_and_escape_messages() {
        let selection = "Select a scrolling area fully inside one application window.";
        assert_eq!(
            StartupFailure::detail(StartupStage::SourceSelection, selection).notice(false),
            Some(selection)
        );
        assert_eq!(
            StartupFailure::detail(
                StartupStage::EscapeRegistration,
                "RegisterHotKey failed: 1409"
            )
            .notice(false),
            Some("Could not register Escape for scrolling capture.")
        );
        assert_eq!(
            StartupFailure::detail(StartupStage::SourceSelection, "source lookup timed out")
                .notice(false),
            Some("Could not start scrolling capture.")
        );
    }

    #[test]
    fn cancellation_never_emits_a_startup_failure_notice() {
        assert_eq!(StartupFailure::cancelled().notice(false), None);
        let failure = StartupFailure::detail(
            StartupStage::CaptureStream,
            "native startup returned after Escape",
        );
        assert_eq!(failure.notice(true), None);
        let session = lifecycle_session();
        session.requests.lock().unwrap().cancel().unwrap();
        assert_eq!(
            failure.notice(session.requests.lock().unwrap().cancelled),
            None
        );
    }
    fn test_panel_geometry() -> PanelGeometry {
        PanelGeometry {
            screen: Rect::new(0.0, 0.0, 1000.0, 800.0),
            selection: Rect::new(300.0, 200.0, 400.0, 400.0),
            width: 200.0,
            height: 100.0,
            backing_scale: 1.0,
        }
    }

    fn lifecycle_session() -> Arc<Session> {
        let id = uuid::Uuid::new_v4();
        Arc::new(Session {
            id,
            requests: Mutex::new(Requests::default()),
            status: Mutex::new(ScrollStatus::new(id)),
            panel_geometry: test_panel_geometry(),
            window_labels: vec![PANEL.to_string(), REGION.to_string()],
            region_showable: AtomicBool::new(false),
            panel_showable: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            cleanup_complete: AtomicBool::new(false),
        })
    }

    #[test]
    fn unexcluded_region_stays_hidden_when_session_windows_are_reshown() {
        let session = lifecycle_session();
        let mut hides = 0;
        assert!(session
            .prepare_windows_region_guide(
                || anyhow::bail!("Could not exclude scrolling capture controls: 0x80070008"),
                || {
                    hides += 1;
                    Ok(())
                },
            )
            .is_ok());
        assert_eq!(hides, 1);
        session.panel_showable.store(true, Ordering::Release);
        let mut shown = Vec::new();
        for _ in 0..2 {
            session.show_windows(|label, role| shown.push((label.to_string(), role)));
        }
        assert_eq!(
            shown,
            vec![(PANEL.to_string(), TransientWindowRole::RecordingControls); 2]
        );
    }

    #[test]
    fn region_exclusion_failure_cannot_continue_without_confirmed_hide() {
        let session = lifecycle_session();
        let failure = session
            .prepare_windows_region_guide(
                || anyhow::bail!("Could not exclude scrolling capture controls: 0x80070008"),
                || anyhow::bail!("HideWindow failed: 0x80070057"),
            )
            .expect_err("an unconfirmed hidden region must abort startup");
        let diagnostic = failure.diagnostic();
        assert!(diagnostic.contains("stage=exclude-region-window"));
        assert!(diagnostic.contains("0x80070008"));
        assert!(diagnostic
            .contains("could not keep region guide hidden: HideWindow failed: 0x80070057"));
        session.show_windows(|_, _| panic!("failed startup must not show either window"));
    }

    #[test]
    fn window_show_policy_waits_for_exclusion_and_preserves_normal_teardown() {
        let session = lifecycle_session();
        session.show_windows(|_, _| panic!("pending windows must stay hidden"));
        assert!(session
            .prepare_windows_region_guide(|| Ok(()), || panic!("excluded guide needs no hiding"))
            .is_ok());
        let mut shown = Vec::new();
        session.show_windows(|label, role| shown.push((label.to_string(), role)));
        assert_eq!(
            shown,
            vec![(REGION.to_string(), TransientWindowRole::ScrollCaptureRegion)]
        );
        session.panel_showable.store(true, Ordering::Release);
        shown.clear();
        session.show_windows(|label, role| shown.push((label.to_string(), role)));
        assert_eq!(
            shown,
            vec![
                (REGION.to_string(), TransientWindowRole::ScrollCaptureRegion),
                (PANEL.to_string(), TransientWindowRole::RecordingControls),
            ]
        );
        session.closing.store(true, Ordering::Release);
        session.show_windows(|_, _| panic!("teardown must not reshow either window"));
    }

    #[test]
    fn destroyed_window_cancels_only_its_own_running_session() {
        let session = lifecycle_session();
        let state = ScrollCaptureState(Mutex::new(Some(Arc::clone(&session))));
        state.cancel_owned(uuid::Uuid::new_v4());
        assert!(!session.requests.lock().unwrap().cancelled);
        state.cancel_owned(session.id);
        assert!(session.requests.lock().unwrap().cancelled);
    }

    #[test]
    fn expected_teardown_does_not_reclassify_startup_failure_as_cancellation() {
        let session = lifecycle_session();
        let state = ScrollCaptureState(Mutex::new(Some(Arc::clone(&session))));
        session.closing.store(true, Ordering::Release);
        state.cancel_owned(session.id);
        assert!(!session.requests.lock().unwrap().cancelled);
    }

    #[test]
    fn close_acknowledgement_does_not_release_session_before_native_removal() {
        let session = lifecycle_session();
        let state = ScrollCaptureState(Mutex::new(Some(Arc::clone(&session))));
        session.closing.store(true, Ordering::Release);
        session.cleanup_complete.store(true, Ordering::Release);
        assert!(!state.release_closed(session.id, false));
        assert!(
            state.is_active(),
            "queued close still owns its window labels"
        );
        assert!(state.release_closed(session.id, true));
        assert!(!state.is_active());
    }

    #[test]
    fn native_removal_does_not_release_before_origin_restoration_finishes() {
        let session = lifecycle_session();
        let state = ScrollCaptureState(Mutex::new(Some(Arc::clone(&session))));
        session.closing.store(true, Ordering::Release);
        assert!(!state.release_closed(session.id, true));
        session.cleanup_complete.store(true, Ordering::Release);
        assert!(state.release_closed(session.id, true));
    }

    #[test]
    fn late_destroyed_and_cleanup_cannot_cancel_or_release_replacement_session() {
        let old = lifecycle_session();
        let state = ScrollCaptureState(Mutex::new(Some(Arc::clone(&old))));
        old.closing.store(true, Ordering::Release);
        old.cleanup_complete.store(true, Ordering::Release);
        assert!(state.release_closed(old.id, true));
        let current = lifecycle_session();
        *state.0.lock().unwrap() = Some(Arc::clone(&current));
        state.cancel_owned(old.id);
        assert!(!state.release_closed(old.id, true));
        assert_eq!(state.get(current.id).unwrap().id, current.id);
        assert!(!current.requests.lock().unwrap().cancelled);
    }

    #[test]
    fn native_removal_wait_observes_progress_and_has_a_deadline() {
        let mut observations = 0;
        assert!(wait_for_window_removal(
            || {
                observations += 1;
                observations == 2
            },
            Duration::from_secs(1)
        ));
        assert_eq!(observations, 2);
        assert!(!wait_for_window_removal(|| false, Duration::ZERO));
        assert!(wait_for_window_removal(|| true, Duration::ZERO));
    }

    #[test]
    fn direct_actions_require_removed_capture_windows_and_otherwise_retain_retryable_asset() {
        for capture_windows_gone in [false, true] {
            for destination in [CompletionDestination::Preview, CompletionDestination::Pin, CompletionDestination::Edit] {
                let deferred = destination == CompletionDestination::Edit;
                assert_eq!(destination.copy_policy() == crate::commands::CaptureCopy::AfterEdit, deferred);
                for copied in [false, true] {
                    if deferred && copied { continue; }
                    let preview = CompletionPreviewDto {
                        id: "completed-scroll".into(),
                        phase: "ready".into(),
                        asset_id: Some("744c9acd-645c-4211-8901-093193625282".into()),
                        kind: "image".into(),
                        title: if copied { "Copied and Saved" } else { "Saved — Copy Failed" }.into(),
                        detail: "1200 × 5400".into(),
                        gif_eligible: false,
                        copied,
                        copy_deferred: deferred,
                    };
                    let mut expected_preview = serde_json::to_value(&preview).unwrap();
                    let blocked = destination != CompletionDestination::Preview && !capture_windows_gone;
                    if blocked {
                        expected_preview["title"] = if deferred {
                            crate::commands::EDITOR_OPEN_FAILED.into()
                        } else {
                            "Could not pin this screenshot.".into()
                        };
                    }
                    let completed = completion_after_teardown(
                        CompletedCapture { preview, destination }, capture_windows_gone,
                    );
                    assert_eq!(completed.destination,
                        if blocked { CompletionDestination::Preview } else { destination });
                    assert_eq!(serde_json::to_value(completed.preview).unwrap(), expected_preview,
                        "teardown fallback must preserve the saved asset, copied state and ready card");
                }
            }
        }
    }

    #[test]
    fn panel_moves_use_physical_pixels_and_clamp_negative_origin_displays() {
        let geometry = PanelGeometry {
            screen: Rect::new(-1600.0, 80.0, 1600.0, 960.0),
            selection: Rect::new(-1500.0, 160.0, 1000.0, 700.0),
            width: 280.0,
            height: 360.0,
            backing_scale: 1.25,
        };
        assert_eq!(
            panel_position(geometry, -1800.25, 111.49, true),
            Some((-1800, 111))
        );
        assert_eq!(
            panel_position(geometry, -9999.0, -9999.0, true),
            Some((-2000, 100))
        );
        assert_eq!(
            panel_position(geometry, 9999.0, 9999.0, true),
            Some((-350, 850))
        );
        let full = PanelGeometry {
            selection: geometry.screen,
            ..geometry
        };
        assert_eq!(
            panel_position(full, -1800.0, 111.0, true),
            Some((-1800, 111))
        );
        assert!(panel_position(full, -1800.0, 111.0, false).is_none());
    }

    #[test]
    fn x11_panel_moves_choose_the_nearest_available_outside_region() {
        let geometry = test_panel_geometry();
        assert_eq!(
            panel_position(geometry, 470.0, 350.0, false),
            Some((710, 350))
        );
        assert_eq!(
            panel_position(geometry, 350.0, 190.0, false),
            Some((350, 90))
        );
        assert_eq!(
            panel_position(geometry, 120.0, 350.0, false),
            Some((90, 350))
        );
        assert_eq!(
            panel_position(geometry, 350.0, 580.0, false),
            Some((350, 610))
        );
        assert_eq!(
            panel_position(geometry, 950.0, 760.0, false),
            Some((800, 700))
        );
        let edge = PanelGeometry {
            selection: Rect::new(0.0, 0.0, 790.0, 800.0),
            ..geometry
        };
        assert_eq!(panel_position(edge, 100.0, 200.0, false), Some((800, 200)));
        let no_room = PanelGeometry {
            selection: Rect::new(0.0, 0.0, 791.0, 800.0),
            ..geometry
        };
        assert!(panel_position(no_room, 100.0, 200.0, false).is_none());
    }

    #[test]
    fn x11_fractional_dpi_rounding_never_reduces_the_capture_gap() {
        let geometry = PanelGeometry {
            screen: Rect::new(-1000.0, -400.0, 1000.0, 800.0),
            selection: Rect::new(-700.3, -200.7, 400.1, 400.2),
            backing_scale: 1.25,
            ..test_panel_geometry()
        };
        for x in (-1500..500).step_by(37) {
            for y in (-800..800).step_by(53) {
                let (x, y) = panel_position(geometry, f64::from(x), f64::from(y), false).unwrap();
                let x = f64::from(x) / geometry.backing_scale;
                let y = f64::from(y) / geometry.backing_scale;
                assert!(x >= geometry.screen.x && y >= geometry.screen.y);
                assert!(x + geometry.width <= geometry.screen.x + geometry.screen.width);
                assert!(y + geometry.height <= geometry.screen.y + geometry.screen.height);
                assert!(
                    x + geometry.width + 10.0 <= geometry.selection.x
                        || x >= geometry.selection.x + geometry.selection.width + 10.0
                        || y + geometry.height + 10.0 <= geometry.selection.y
                        || y >= geometry.selection.y + geometry.selection.height + 10.0
                );
            }
        }
    }

    #[test]
    fn panel_moves_reject_invalid_coordinates_or_unrepresentable_geometry() {
        let geometry = test_panel_geometry();
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(panel_position(geometry, invalid, 100.0, true).is_none());
            assert!(panel_position(geometry, 100.0, invalid, false).is_none());
        }
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(panel_position(
                PanelGeometry {
                    backing_scale: scale,
                    ..geometry
                },
                0.0,
                0.0,
                true
            )
            .is_none());
        }
        assert!(panel_position(
            PanelGeometry {
                width: 1001.0,
                ..geometry
            },
            0.0,
            0.0,
            true
        )
        .is_none());
        assert!(panel_position(
            PanelGeometry {
                selection: Rect::new(-1.0, 0.0, 10.0, 10.0),
                ..geometry
            },
            0.0,
            0.0,
            true
        )
        .is_none());
    }

    #[test]
    fn controls_stay_outside_capture_including_negative_screen_coordinates() {
        let screen = Rect::new(-1400.0, -200.0, 1400.0, 900.0);
        let (frame, compact) =
            panel_frame(screen, Rect::new(50.0, 30.0, 1040.0, 800.0), false).unwrap();
        assert!(!compact);
        assert_eq!(frame.x, -300.0);
        assert_eq!((frame.width, frame.height), (280.0, 360.0));
        let (wide_frame, compact) =
            panel_frame(screen, Rect::new(50.0, 30.0, 900.0, 800.0), false).unwrap();
        assert!(!compact);
        assert_eq!((wide_frame.width, wide_frame.height), (320.0, 400.0));
        assert!(wide_frame.x >= screen.x + 50.0 + 900.0 + 10.0);
        let (_, compact) =
            panel_frame(screen, Rect::new(0.0, 100.0, 1400.0, 800.0), false).unwrap();
        assert!(compact);
        assert!(panel_frame(screen, Rect::new(0.0, 0.0, 1400.0, 900.0), false).is_none());
    }
    #[test]
    fn full_display_controls_require_exclusion_and_fit_the_display() {
        for screen in [
            Rect::new(-1400.0, -200.0, 1400.0, 900.0),
            Rect::new(1920.0, 300.0, 240.0, 96.0),
        ] {
            let selection = Rect::new(0.0, 0.0, screen.width, screen.height);
            // X11 has no native control exclusion and must fail safely.
            assert!(panel_frame(screen, selection, false).is_none());
            // SCK/WGC may use capture-excluded compact controls inside a
            // full-display selection, including at negative desktop origins.
            let (panel, compact) = panel_frame(screen, selection, true).unwrap();
            assert!(compact);
            assert!(panel.x >= screen.x && panel.y >= screen.y);
            assert!(panel.x + panel.width <= screen.x + screen.width);
            assert!(panel.y + panel.height <= screen.y + screen.height);
        }
    }

    #[test]
    fn detail_crop_keeps_native_width_and_follows_the_accepted_edge_within_budget() {
        assert_eq!(
            detail_region((1180, 8000), (3000, 1280), false),
            Some(DetailRegion {
                top: 2744,
                width: 1180,
                height: 1536
            })
        );
        assert_eq!(
            detail_region((1180, 8000), (3000, 1280), true),
            Some(DetailRegion {
                top: 3000,
                width: 1180,
                height: 1536
            })
        );
        // Very wide physical captures obey the independent 4 Mi-pixel budget.
        let wide = detail_region((8192, 8000), (2000, 1280), false).unwrap();
        assert_eq!(
            wide,
            DetailRegion {
                top: 2768,
                width: 8192,
                height: 512
            }
        );
        assert_eq!(wide.width * wide.height, MAX_DETAIL_PIXELS);
        assert_eq!(
            detail_region((1180, 1280), (0, 1280), false).unwrap().top,
            0
        );
        assert_eq!(
            detail_region((1180, 8000), (7800, 1280), true).unwrap().top,
            6464
        );
        assert!(detail_region((1180, 0), (0, 0), true).is_none());
    }

    #[test]
    fn detail_png_and_coordinates_publish_as_one_snapshot_even_when_encoding_lags() {
        let image = RgbaImage::from_fn(37, 69, |x, y| {
            image::Rgba([x as u8, y as u8, (x + y) as u8, 255])
        });
        let encoded = encode_detail(DetailFrame {
            revision: 5,
            left: 0,
            top: -404,
            display_scale: 2.0,
            image: image.clone(),
        })
        .unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(
                encoded
                    .image
                    .strip_prefix("data:image/png;base64,")
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8(), image);
        assert_eq!(
            (
                encoded.width,
                encoded.height,
                encoded.top,
                encoded.display_scale
            ),
            (37, 69, -404, 2.0)
        );
        let mut status = ScrollStatus::new(uuid::Uuid::new_v4());
        status.content_origin = -808;
        status.revision = 7;
        publish_preview(&mut status, Some(encoded.clone()));
        // Current document geometry must not relabel an older PNG.
        let detail = status.detail_preview.as_ref().unwrap();
        assert_eq!((detail.revision, detail.top), (5, -404));
        let mut revisited = encoded.clone();
        revisited.top = 120;
        publish_preview(&mut status, Some(revisited));
        assert_eq!(status.detail_preview.as_ref().unwrap().top, 120);
        let mut obsolete = encoded;
        obsolete.revision = 4;
        publish_preview(&mut status, Some(obsolete));
        publish_preview(&mut status, None);
        let retained = status.detail_preview.as_ref().unwrap();
        assert_eq!((retained.revision, retained.top), (5, 120));
        let png = base64::engine::general_purpose::STANDARD
            .decode(
                retained
                    .image
                    .strip_prefix("data:image/png;base64,")
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8(), image);
    }

    #[test]
    fn busy_preview_encoder_does_not_build_or_queue_more_images() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let preview = PreviewSender {
            sender,
            available: Arc::new(AtomicBool::new(true)),
        };
        assert!(preview.try_submit(|| Some(DetailFrame {
            revision: 1,
            left: 0,
            top: 0,
            display_scale: 2.0,
            image: RgbaImage::new(1, 1),
        })));
        assert!(!preview.try_submit(|| panic!("a busy encoder must skip image construction")));
        receiver.recv().unwrap();
        // Receiving is not sufficient: the encoder must finish before a new
        // document snapshot can occupy memory or consume stitching time.
        assert!(!preview.try_submit(|| panic!("the running encode still owns the permit")));
        preview.available.store(true, Ordering::Release);
        assert!(!preview.try_submit(|| None));
        assert!(preview.available.load(Ordering::Acquire));
        drop(receiver);
        assert!(!preview.try_submit(|| Some(DetailFrame {
            revision: 1,
            left: 0,
            top: 0,
            display_scale: 2.0,
            image: RgbaImage::new(1, 1),
        })));
        assert!(preview.available.load(Ordering::Acquire));
    }

    #[test]
    fn cancellation_rejects_pending_finish_and_commit_is_single_flight() {
        let mut requests = Requests::default();
        let (reply, receive) = mpsc::channel();
        requests
            .finish(FinishRequest {
                since: Instant::now(),
                allow_partial: false,
                destination: CompletionDestination::Preview,
                reply,
            })
            .unwrap();
        requests.cancel().unwrap();
        assert!(receive.recv().unwrap().is_err());
        let (reply, _) = mpsc::channel();
        assert!(requests
            .finish(FinishRequest {
                since: Instant::now(),
                allow_partial: false,
                destination: CompletionDestination::Preview,
                reply
            })
            .is_err());
        let mut requests = Requests {
            saving: true,
            ..Requests::default()
        };
        assert!(requests.cancel().is_err());
    }
    #[test]
    fn pending_finish_stays_exclusive_while_native_stop_and_drain_owns_request() {
        let make_request = |destination| {
            let (reply, receive) = mpsc::channel();
            (
                FinishRequest {
                    since: Instant::now(),
                    allow_partial: false,
                    destination,
                    reply,
                },
                receive,
            )
        };
        for (first_destination, other_destination) in [
            (CompletionDestination::Preview, CompletionDestination::Pin),
            (CompletionDestination::Pin, CompletionDestination::Preview),
            (CompletionDestination::Edit, CompletionDestination::Preview),
            (CompletionDestination::Pin, CompletionDestination::Edit),
        ] {
            let mut requests = Requests::default();
            let (first, first_reply) = make_request(first_destination);
            requests.finish(first).unwrap();
            let in_flight = requests.finish.take().unwrap();
            let (duplicate, _) = make_request(other_destination);
            assert!(requests.finish(duplicate).is_err());
            assert_eq!(in_flight.destination, first_destination,
                "a competing action cannot change the accepted completion destination");
            assert!(
                requests.finish.is_none(),
                "an in-flight request must not enqueue a second save"
            );
            requests.finish_failed();
            in_flight.reply.send(Err("save failed".into())).unwrap();
            assert!(first_reply.recv().unwrap().is_err());
            let (retry, retry_reply) = make_request(other_destination);
            requests.finish(retry).unwrap();
            assert_eq!(requests.finish.as_ref().unwrap().destination, other_destination);
            requests.cancel().unwrap();
            assert_eq!(retry_reply.recv().unwrap().unwrap_err(), INACTIVE);
        }
    }

    #[test]
    fn partial_pin_and_edit_are_rejected_without_claiming_the_finish_gate() {
        let mut requests = Requests::default();
        let (reply, _) = mpsc::channel();
        let error = requests.finish(FinishRequest {
            since: Instant::now(),
            allow_partial: true,
            destination: CompletionDestination::Pin,
            reply,
        }).unwrap_err();
        assert_eq!(error, PIN_PARTIAL);
        assert!(!requests.finishing && requests.finish.is_none());
        let (reply, _) = mpsc::channel();
        assert!(requests.finish(FinishRequest {
            since: Instant::now(),
            allow_partial: true,
            destination: CompletionDestination::Edit,
            reply,
        }).is_err());
        assert!(!requests.finishing && requests.finish.is_none());

        let (reply, _) = mpsc::channel();
        requests.finish(FinishRequest {
            since: Instant::now(),
            allow_partial: true,
            destination: CompletionDestination::Preview,
            reply,
        }).unwrap();
        assert!(requests.finishing);
    }

    #[test]
    fn restarting_a_source_has_its_own_first_frame_deadline_without_discarding_document() {
        let id = uuid::Uuid::new_v4();
        let session = Session {
            id,
            requests: Mutex::new(Requests::default()),
            status: Mutex::new(ScrollStatus::new(id)),
            panel_geometry: test_panel_geometry(),
            window_labels: vec![PANEL.to_string(), REGION.to_string()],
            region_showable: AtomicBool::new(false),
            panel_showable: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            cleanup_complete: AtomicBool::new(false),
        };
        let mut stitcher = Stitcher::new(32, 64).unwrap();
        assert!(!stitcher.first_frame_timed_out(Duration::from_secs(8)));
        assert!(stitcher.first_frame_timed_out(Duration::from_secs(9)));
        let pixels = vec![127; 32 * 64 * 4];
        let make_frame = || ScrollFrame {
            pixels: pixels.clone(),
            width: 32,
            height: 64,
            stride: 128,
            sequence: 1,
            captured_at: Instant::now(),
            dropped_frames: 0,
        };
        stitcher.accept(make_frame(), &session).unwrap();
        let saved = stitcher.document.image().unwrap();
        assert!(
            !stitcher.first_frame_timed_out(Duration::from_secs(60)),
            "idle SCK is healthy after its first frame"
        );
        stitcher.reset_source_sequence();
        assert_eq!(stitcher.document.frame_count(), 1);
        assert_eq!(stitcher.document.image().unwrap(), saved);
        assert!(
            stitcher.first_frame_timed_out(Duration::from_secs(9)),
            "an older document cannot mask a stalled replacement source"
        );
        stitcher.accept(make_frame(), &session).unwrap();
        assert!(!stitcher.first_frame_timed_out(Duration::from_secs(60)));
        assert_eq!(stitcher.document.image().unwrap(), saved);
    }

    #[test]
    fn revisiting_updates_detail_direction_without_growing_document_and_unmatched_keeps_pixels() {
        let id = uuid::Uuid::new_v4();
        let session = Session {
            id,
            requests: Mutex::new(Requests::default()),
            status: Mutex::new(ScrollStatus::new(id)),
            panel_geometry: test_panel_geometry(),
            window_labels: vec![PANEL.to_string(), REGION.to_string()],
            region_showable: AtomicBool::new(false),
            panel_showable: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            cleanup_complete: AtomicBool::new(false),
        };
        let page = RgbaImage::from_fn(192, 900, |x, y| {
            let mut value = (u64::from(y) + 1).wrapping_mul(0x9e37_79b9);
            value ^= (u64::from(x) + 3).wrapping_mul(0x85eb_ca6b);
            value ^= value >> 16;
            image::Rgba([
                (value >> 3) as u8,
                (value >> 11) as u8,
                (value >> 19) as u8,
                255,
            ])
        });
        let native_frame = |image: RgbaImage, sequence| {
            let (width, height) = image.dimensions();
            let mut pixels = image.into_raw();
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            ScrollFrame {
                pixels,
                width,
                height,
                stride: width as usize * 4,
                sequence,
                captured_at: Instant::now(),
                dropped_frames: 0,
            }
        };
        let frame_at = |top, sequence| {
            native_frame(
                image::imageops::crop_imm(&page, 0, top, 192, 240).to_image(),
                sequence,
            )
        };
        let mut stitcher = Stitcher::new(192, 240).unwrap();
        stitcher.accept(frame_at(300, 1), &session).unwrap();
        stitcher.accept(frame_at(420, 2), &session).unwrap();
        assert_eq!(stitcher.revision, 2);
        assert!(!stitcher.detail_follows_top);
        stitcher.accept(frame_at(360, 3), &session).unwrap();
        assert!(stitcher.connected);
        assert_eq!(stitcher.document.viewport(), (60, 240));
        assert_eq!(
            stitcher.revision, 2,
            "a revisit must not advance the document revision"
        );
        assert!(stitcher.detail_follows_top);
        let accepted_viewport = stitcher.document.viewport();
        let accepted = stitcher.document.preview_region(0, 0, 192, 360).unwrap();
        stitcher
            .accept(
                native_frame(
                    RgbaImage::from_pixel(192, 240, image::Rgba([0, 0, 0, 255])),
                    4,
                ),
                &session,
            )
            .unwrap();
        assert!(!stitcher.connected);
        assert_eq!(stitcher.revision, 2);
        assert_eq!(stitcher.document.viewport(), accepted_viewport);
        assert_eq!(
            stitcher.document.preview_region(0, 0, 192, 360).unwrap(),
            accepted
        );
        stitcher.accept(frame_at(180, 5), &session).unwrap();
        assert!(stitcher.connected);
        assert_eq!(stitcher.revision, 3);
        assert_eq!(session.status.lock().unwrap().content_origin, -120);
        assert_eq!(
            stitcher.document.preview_region(0, 0, 192, 480).unwrap(),
            image::imageops::crop_imm(&page, 0, 180, 192, 480).to_image()
        );
    }

    #[test]
    fn raw_frame_conversion_respects_stride_and_odd_dimensions() {
        let image = rgba(ScrollFrame {
            pixels: vec![3, 2, 1, 0, 6, 5, 4, 0, 9, 8, 7, 0, 99, 99, 99, 99],
            width: 3,
            height: 1,
            stride: 16,
            sequence: 1,
            captured_at: Instant::now(),
            dropped_frames: 0,
        })
        .unwrap();
        assert_eq!(
            image.into_raw(),
            vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255]
        );
    }
