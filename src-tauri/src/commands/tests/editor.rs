use crate::commands::editor::{
    commit_editor_update, crop_editor_source, editor_save_destination, parse_editor_save_action,
    validate_editor_annotation_document, write_editor_save, EditorCropPixels, EditorSaveAction,
    EDITOR_ACTION_INVALID_ERROR, EDITOR_SAVE_ERROR,
};
use crate::core::annotation::AnnotationDocument;
use crate::state::ApprovedEditorSave;
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;

#[test]
fn editor_document_must_match_asset_pixels_and_aspect_ratio() {
    let document = AnnotationDocument::from_json(
        r#"{"schemaVersion":1,"canvas":{"width":400,"height":300},"sourcePixels":{"width":800,"height":600},"marks":[]}"#,
    )
    .unwrap();
    validate_editor_annotation_document(&document, (800, 600)).unwrap();
    assert!(validate_editor_annotation_document(&document, (801, 600)).is_err());

    let mut wrong_aspect = document;
    wrong_aspect.canvas.width = 500.0;
    assert!(validate_editor_annotation_document(&wrong_aspect, (800, 600)).is_err());
}

#[test]
fn editor_crop_uses_the_exact_staged_source_pixels_and_rejects_bad_bounds() {
    let image = image::RgbaImage::from_fn(8, 6, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();

    let cropped = crop_editor_source(
        &png,
        (8, 6),
        EditorCropPixels {
            x: 2,
            y: 1,
            width: 4,
            height: 3,
        },
    )
    .unwrap();
    let cropped = image::load_from_memory_with_format(&cropped, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(cropped.dimensions(), (4, 3));
    assert_eq!(cropped.get_pixel(0, 0).0, [2, 1, 0, 255]);
    assert_eq!(cropped.get_pixel(3, 2).0, [5, 3, 0, 255]);

    assert!(crop_editor_source(
        &png,
        (8, 6),
        EditorCropPixels {
            x: 7,
            y: 0,
            width: 2,
            height: 1,
        },
    )
    .is_err());

    let smaller = image::DynamicImage::new_rgba8(4, 3);
    let mut smaller_png = Cursor::new(Vec::new());
    smaller
        .write_to(&mut smaller_png, image::ImageFormat::Png)
        .unwrap();
    assert!(crop_editor_source(
        &smaller_png.into_inner(),
        (8, 6),
        EditorCropPixels {
            x: 0,
            y: 0,
            width: 4,
            height: 3,
        },
    )
    .is_err());
}

#[test]
fn annotate_defers_clipboard_access_including_when_save_fails() {
    let writes = Cell::new(0);
    let write = || {
        writes.set(writes.get() + 1);
        true
    };
    assert!(!crate::commands::CaptureCopy::AfterEdit.copy_now(write));
    assert_eq!(commit_editor_update(|| Err::<(), _>("save failed"), write), Err("save failed"));
    assert_eq!(writes.get(), 0);
    assert!(crate::commands::CaptureCopy::Immediate.copy_now(write));
    assert_eq!(writes.get(), 1);
}

#[test]
fn editor_save_action_matches_its_native_destination() {
    assert_eq!(
        parse_editor_save_action(None, false).unwrap_err(),
        EDITOR_ACTION_INVALID_ERROR
    );
    assert_eq!(
        parse_editor_save_action(Some("save"), false).unwrap(),
        EditorSaveAction::Save
    );
    assert_eq!(
        parse_editor_save_action(Some("save-as"), true).unwrap(),
        EditorSaveAction::SaveAs
    );
    assert!(parse_editor_save_action(Some("save"), true).is_err());
    assert_eq!(parse_editor_save_action(Some("save-and-copy"), false).unwrap(), EditorSaveAction::SaveAndCopy);
    assert!(parse_editor_save_action(Some("save-and-copy"), true).is_err());
    assert!(parse_editor_save_action(Some("save-as"), false).is_err());
}

#[test]
fn editor_save_destination_requires_the_native_token_without_consuming_it() {
    let label = "editor-00000000-0000-0000-0000-000000000001";
    let token = uuid::Uuid::new_v4();
    let path = PathBuf::from("/tmp/kiri-approved.png");
    let destinations = HashMap::from([(
        label.to_string(),
        ApprovedEditorSave {
            token,
            path: path.clone(),
        },
    )]);

    assert_eq!(
        editor_save_destination(&destinations, label, Some(token)).unwrap(),
        Some(path.clone())
    );
    assert_eq!(
        editor_save_destination(&destinations, label, Some(token)).unwrap(),
        Some(path)
    );
    assert!(editor_save_destination(&destinations, label, Some(uuid::Uuid::new_v4())).is_err());
    assert!(destinations.contains_key(label));
}

#[test]
fn editor_revision_mismatch_retains_tokens_and_skips_external_action() {
    let label = "editor-00000000-0000-0000-0000-000000000001";
    let mut annotations = HashMap::from([(label, "annotation-token")]);
    let mut destinations = HashMap::from([(label, "save-token")]);
    let external_action_ran = Cell::new(false);

    let result = commit_editor_update(
        || Err::<String, _>("revision mismatch"),
        || {
            annotations.remove(label);
            destinations.remove(label);
            external_action_ran.set(true);
            true
        },
    );

    assert_eq!(result, Err("revision mismatch"));
    assert_eq!(annotations.get(label), Some(&"annotation-token"));
    assert_eq!(destinations.get(label), Some(&"save-token"));
    assert!(!external_action_ran.get());
}

#[test]
fn editor_committed_action_returns_revision_even_when_external_action_fails() {
    let label = "editor-00000000-0000-0000-0000-000000000001";
    let mut annotations = HashMap::from([(label, "annotation-token")]);
    let mut destinations = HashMap::from([(label, "save-token")]);

    let result = commit_editor_update(
        || Ok::<String, &str>("next-revision".into()),
        || {
            annotations.remove(label);
            destinations.remove(label);
            false
        },
    )
    .unwrap();

    assert_eq!(result, ("next-revision".into(), false));
    assert!(!annotations.contains_key(label));
    assert!(!destinations.contains_key(label));
}

#[test]
fn editor_save_failures_return_stable_errors() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("capture.png");
    std::fs::write(&output, b"old").unwrap();
    write_editor_save(&output, b"new-png").unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), b"new-png");

    assert_eq!(
        write_editor_save(directory.path(), b"png").unwrap_err(),
        EDITOR_SAVE_ERROR
    );
    assert!(directory.path().is_dir());
    assert!(!std::fs::read_dir(directory.path())
        .unwrap()
        .any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".kiri-export-")));
}
