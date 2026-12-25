use crate::commands::library::{complete_library_deletion, validate_replacement_metadata};
use crate::core::asset::{CaptureAsset, CaptureKind};
use crate::core::library::{AssetLibrary, AssetLibraryError};
use crate::core::library_location::LibraryLocationError;
use std::cell::Cell;
use std::io::Cursor;

#[test]
fn removing_missing_record_notifies_after_commit_even_when_cleanup_fails() {
    for blocked_cleanup in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let mut library = AssetLibrary::open(root.clone()).unwrap();
        let asset = library
            .import_data(b"flat", CaptureKind::Image, "png", 1, 1, None, None, None)
            .unwrap();
        std::fs::remove_file(library.asset_url(&asset)).unwrap();
        let source = root
            .join("Annotations")
            .join(format!("{}.source.png", asset.id));
        if blocked_cleanup {
            std::fs::create_dir(&source).unwrap();
        }

        let deletion = library
            .remove_missing_asset(&asset.id)
            .map_err(LibraryLocationError::from);
        if blocked_cleanup {
            assert!(matches!(
                &deletion,
                Err(LibraryLocationError::Library(
                    AssetLibraryError::CleanupFailed { failed_files: 1 }
                ))
            ));
        }
        let notifications = Cell::new(0);
        let result = complete_library_deletion(deletion, || {
            notifications.set(notifications.get() + 1);
            assert!(library.asset_by_id(&asset.id).is_none());
            assert!(AssetLibrary::open(root.clone())
                .unwrap()
                .asset_by_id(&asset.id)
                .is_none());
        });
        assert_eq!(notifications.get(), 1);
        assert_eq!(result.is_err(), blocked_cleanup);
        if blocked_cleanup {
            assert!(result.unwrap_err().contains("file(s) could not be removed"));
            assert!(source.is_dir());
        }
    }
}

#[test]
fn rejected_missing_record_removal_does_not_notify_or_delete() {
    let directory = tempfile::tempdir().unwrap();
    let mut library = AssetLibrary::open(directory.path().to_path_buf()).unwrap();
    let asset = library
        .import_data(b"flat", CaptureKind::Image, "png", 1, 1, None, None, None)
        .unwrap();
    let deletion = library
        .remove_missing_asset(&asset.id)
        .map_err(LibraryLocationError::from);
    assert!(matches!(
        &deletion,
        Err(LibraryLocationError::Library(
            AssetLibraryError::AssetFileStillPresent
        ))
    ));
    assert!(complete_library_deletion(deletion, || panic!("deletion did not commit")).is_err());
    assert!(library.asset_by_id(&asset.id).is_some());
    assert_eq!(std::fs::read(library.asset_url(&asset)).unwrap(), b"flat");
}

#[test]
fn replacement_png_must_decode_and_match_the_indexed_dimensions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("replacement.png");
    let mut encoded = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(10, 20)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(&path, encoded.into_inner()).unwrap();
    let mut asset = CaptureAsset {
        id: uuid::Uuid::new_v4(),
        kind: CaptureKind::Image,
        created_at: 1.0,
        filename: "missing.png".into(),
        title: None,
        ocr_text: None,
        ocr_original_text: None,
        ocr_revision: None,
        indexed_ocr_text: None,
        qr_text: None,
        tags: Vec::new(),
        pixel_width: 10,
        pixel_height: 20,
        duration: None,
        source_application: None,
        is_favorite: false,
        trashed_at: None,
    };

    assert!(validate_replacement_metadata(&asset, &path).is_ok());
    asset.pixel_width = 11;
    assert!(validate_replacement_metadata(&asset, &path).is_err());
    std::fs::write(&path, b"\x89PNG\r\n\x1a\ntruncated").unwrap();
    assert!(validate_replacement_metadata(&asset, &path).is_err());
}
