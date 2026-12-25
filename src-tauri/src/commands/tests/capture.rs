use crate::commands::capture_confirm::{
    capture_failure_requires_global_error, crop_annotation_source, save_capture_confirmation,
    stage_capture_annotation, validate_staged_capture_annotation, CaptureConfirmationFailure,
};
use crate::commands::capture_io::validate_capture_png;
use crate::core::annotation::AnnotationDocument;
use crate::core::asset::CaptureKind;
use crate::core::geometry::Rect;
use crate::core::library::AssetLibrary;
use std::cell::Cell;
use std::io::Cursor;

#[test]
fn capture_confirmation_validates_png_before_consuming_the_session() {
    let image = image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 6));
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();

    assert_eq!(validate_capture_png(&png, 8, 6).unwrap(), (8, 6));
    assert!(validate_capture_png(&png, 7, 6).is_err());
    assert!(validate_capture_png(&png[..png.len() - 1], 8, 6).is_err());
    assert!(validate_capture_png(b"not a png", 8, 6).is_err());

    let mut oversized_header = png.clone();
    oversized_header[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(validate_capture_png(&oversized_header, 8, 6).is_err());
}

fn retryable_capture_fixture() -> (std::sync::Mutex<crate::state::CaptureFlow>, crate::protocol::ProtocolStore, String, AnnotationDocument) {
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 6))
        .write_to(&mut png, image::ImageFormat::Png).unwrap();
    let session = crate::state::CaptureSession {
        capture_id: uuid::Uuid::new_v4(),
        initial_mode: crate::state::CaptureMode::Screenshot,
        display: crate::capture::CapturedDisplay {
            png_data: png.into_inner().into(), pixel_width: 8, pixel_height: 6,
            screen_frame: Rect::new(0.0, 0.0, 4.0, 3.0), window_rects: Vec::new(),
            display_id: 1, display_identity: None, backing_scale: 2.0,
        },
        source_application: Some("Test source".into()), guide_hint: None, return_pid: Some(123),
        was_kiri_frontmost: false, hidden_windows: vec!["library".into()],
        overlay_labels: vec!["overlay".into()], annotation: None,
    };
    let store = crate::protocol::ProtocolStore::new();
    let token = crate::protocol::set_frozen_png(&store, session.capture_id, session.display.png_data.clone());
    let document = AnnotationDocument::from_json(
        r#"{"schemaVersion":1,"canvas":{"width":2,"height":1.5},"sourcePixels":{"width":4,"height":3},"marks":[{"kind":"mosaic","id":1,"points":[{"x":1,"y":1}],"brushDiameter":20,"intensity":"standard","style":"pixel"}]}"#,
    ).unwrap();
    (std::sync::Mutex::new(crate::state::CaptureFlow { session: Some(session) }), store, token, document)
}

#[test]
fn capture_confirmation_save_failure_preserves_session_resources_and_retry_saves_once() {
    let (capture, store, frozen_token, document) = retryable_capture_fixture();
    let selection = Rect::new(0.25, 0.5, 2.0, 1.5);
    let capture_id = capture.lock().unwrap().session.as_ref().unwrap().capture_id;
    let first_token = stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", selection, document.clone()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut library = AssetLibrary::open(directory.path().to_path_buf()).unwrap();
    let assets = directory.path().join("Assets");
    let available_assets = directory.path().join("Assets-ready");
    std::fs::rename(&assets, &available_assets).unwrap();
    std::fs::write(&assets, b"injected unavailable asset directory").unwrap();
    let invalidations = Cell::new(0);
    let invalidate = |session: &crate::state::CaptureSession| {
        invalidations.set(invalidations.get() + 1);
        crate::protocol::clear_frozen_png_for_capture(&store, session.capture_id);
    };
    let save = |library: &mut AssetLibrary, session: &crate::state::CaptureSession| {
        assert!(capture.try_lock().is_ok(), "native/library work must not retain the capture mutex");
        let staged = session.annotation.as_ref().unwrap();
        let source = crop_annotation_source(&session.display, staged.selection, staged.document.source_pixels).unwrap();
        library.import_data_with_annotation_project(&source, CaptureKind::Image, "png", 4, 3,
            None, session.source_application.clone(), None, &source, &serde_json::to_value(&staged.document).unwrap())
            .map_err(|error| CaptureConfirmationFailure { message: error.to_string(), copied: false })
    };
    let first = save_capture_confirmation(&capture, false, capture_id, uuid::Uuid::parse_str(&first_token).unwrap(),
        |session| save(&mut library, session), invalidate);
    assert!(first.is_err());
    assert!(capture.lock().unwrap().session.is_some(), "a failed save must retain the active capture for retry");
    {
        let flow = capture.lock().unwrap();
        let retained = flow.session.as_ref().unwrap();
        assert_eq!(retained.capture_id, capture_id);
        assert_eq!(retained.annotation.as_ref().unwrap().token.to_string(), first_token);
        assert_eq!(retained.annotation.as_ref().unwrap().document.to_json().unwrap(), document.to_json().unwrap());
    }
    assert_eq!(invalidations.get(), 0);
    assert!(crate::protocol::frozen_png_for_path(&store, &format!("frozen/{frozen_token}.png")).is_some());
    assert!(library.all_assets(false).is_empty());

    std::fs::remove_file(&assets).unwrap();
    std::fs::rename(&available_assets, &assets).unwrap();
    let retry_token = stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", selection, document).unwrap();
    assert_ne!(first_token, retry_token);
    let (completed, asset) = save_capture_confirmation(&capture, false, capture_id, uuid::Uuid::parse_str(&retry_token).unwrap(),
        |session| save(&mut library, session), invalidate).unwrap();
    assert_eq!(completed.capture_id, capture_id);
    assert!(completed.annotation.as_ref().unwrap().document.has_marks());
    assert_eq!(completed.return_pid, Some(123));
    assert_eq!(completed.hidden_windows, vec!["library"]);
    assert!(capture.lock().unwrap().session.is_none());
    assert_eq!(invalidations.get(), 1);
    assert!(crate::protocol::frozen_png_for_path(&store, &format!("frozen/{frozen_token}.png")).is_none());
    assert_eq!(library.all_assets(false).len(), 1);
    assert!(library.asset_url(&asset).is_file());
    let project = library.load_editor_snapshot(&asset.id).unwrap();
    assert_eq!(project.state, crate::core::library::EditorAnnotationState::Valid);
    assert_eq!(project.document, Some(serde_json::to_value(&completed.annotation.as_ref().unwrap().document).unwrap()));
    assert!(stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", selection,
        completed.annotation.unwrap().document).is_err(), "a completed capture cannot be imported again");
}

#[test]
fn capture_confirmation_pending_completion_rejects_before_saving_or_invalidating() {
    let (capture, _, _, document) = retryable_capture_fixture();
    let capture_id = capture.lock().unwrap().session.as_ref().unwrap().capture_id;
    let token = stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", Rect::new(0.25, 0.5, 2.0, 1.5), document).unwrap();
    let result = save_capture_confirmation(&capture, true, capture_id, uuid::Uuid::parse_str(&token).unwrap(),
        |_| -> Result<(), CaptureConfirmationFailure> { panic!("pending completion must block clipboard/library work") },
        |_| panic!("pending completion must retain resources"));
    assert!(result.is_err());
    assert!(capture.lock().unwrap().session.is_some());
}

#[test]
fn capture_confirmation_cancel_destroy_and_replacement_never_resurrect_or_overwrite_sessions() {
    for ending in ["cancel", "destroy", "replace"] {
        for saved in [false, true] {
            let (capture, store, old_frozen_token, document) = retryable_capture_fixture();
            let capture_id = capture.lock().unwrap().session.as_ref().unwrap().capture_id;
            let token = stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", Rect::new(0.25, 0.5, 2.0, 1.5), document).unwrap();
            let (replacement, _, _, _) = retryable_capture_fixture();
            let replacement = replacement.lock().unwrap().session.take().unwrap();
            let replacement_id = replacement.capture_id;
            let replacement_token = std::cell::RefCell::new(None);
            let invalidations = Cell::new(0);
            let result = save_capture_confirmation(&capture, false, capture_id, uuid::Uuid::parse_str(&token).unwrap(), |_| {
                let ended = {
                    let mut flow = capture.lock().unwrap();
                    if ending == "destroy" { flow.destroy_overlay("overlay").unwrap().1.unwrap() }
                    else { flow.session.take().unwrap() }
                };
                // The normal cancel/Destroyed handler clears only its resources.
                crate::protocol::clear_frozen_png_for_capture(&store, ended.capture_id);
                if ending == "replace" {
                    *replacement_token.borrow_mut() = Some(crate::protocol::set_frozen_png(&store,
                        replacement_id, replacement.display.png_data.clone()));
                    capture.lock().unwrap().session = Some(replacement);
                }
                if saved { Ok(()) } else { Err(CaptureConfirmationFailure { message: "injected save failure".into(), copied: false }) }
            }, |session| {
                invalidations.set(invalidations.get() + 1);
                crate::protocol::clear_frozen_png_for_capture(&store, session.capture_id);
            });
            assert_eq!(result.is_ok(), saved, "{ending}: durable success must not become a retry error");
            assert_eq!(capture.lock().unwrap().session.as_ref().map(|s| s.capture_id),
                (ending == "replace").then_some(replacement_id), "{ending}: do not restore or consume another session");
            assert_eq!(invalidations.get(), usize::from(saved));
            assert!(crate::protocol::frozen_png_for_path(&store, &format!("frozen/{old_frozen_token}.png")).is_none());
            if let Some(token) = replacement_token.borrow().as_ref() {
                assert!(crate::protocol::frozen_png_for_path(&store, &format!("frozen/{token}.png")).is_some());
            }
            if let Ok((session, ())) = result {
                assert_eq!(session.overlay_labels, vec!["overlay"], "retain the saved owner's identity for completion reconciliation");
            }
        }
    }
}

#[test]
fn capture_confirmation_success_consumes_once_even_if_annotation_is_restaged_during_saving() {
    let (capture, _, _, document) = retryable_capture_fixture();
    let capture_id = capture.lock().unwrap().session.as_ref().unwrap().capture_id;
    let selection = Rect::new(0.25, 0.5, 2.0, 1.5);
    let token = stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", selection, document.clone()).unwrap();
    let annotation_token = uuid::Uuid::parse_str(&token).unwrap();
    let (session, ()) = save_capture_confirmation(&capture, false, capture_id, annotation_token, |_| {
        stage_capture_annotation(&mut capture.lock().unwrap(), "overlay", selection, document).unwrap();
        Ok(())
    }, |_| {}).unwrap();
    assert_eq!(session.annotation.unwrap().token, annotation_token);
    assert!(capture.lock().unwrap().session.is_none());
}

#[test]
fn capture_double_failure_requires_a_global_error_after_the_overlay_closes() {
    assert!(capture_failure_requires_global_error(false));
    assert!(!capture_failure_requires_global_error(true));
}

#[test]
fn editable_capture_source_matches_the_staged_pixel_dimensions() {
    let image = image::RgbaImage::from_fn(8, 6, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let display = crate::capture::CapturedDisplay {
        png_data: png.into_inner().into(),
        pixel_width: 8,
        pixel_height: 6,
        screen_frame: Rect::new(0.0, 0.0, 4.0, 3.0),
        window_rects: Vec::new(),
        display_id: 1,
        display_identity: None,
        backing_scale: 2.0,
    };
    let selection = Rect::new(0.25, 0.5, 2.0, 1.5);
    let document = AnnotationDocument::from_json(
        r#"{"schemaVersion":1,"canvas":{"width":2,"height":1.5},"sourcePixels":{"width":4,"height":3},"marks":[{"kind":"mosaic","id":1,"points":[{"x":1,"y":1}],"brushDiameter":20,"intensity":"standard","style":"pixel"}]}"#,
    )
    .unwrap();
    validate_staged_capture_annotation(&display, selection, &document).unwrap();
    let source = crop_annotation_source(&display, selection, document.source_pixels).unwrap();
    let cropped =
        image::load_from_memory_with_format(&source, image::ImageFormat::Png).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (4, 3));
    assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [1, 1, 0, 255]);
}
