use super::*;

    #[test]
    fn first_element_tolerates_attributes() {
        let xml = r#"<objectdef><template type="string">scene_minigame</template></objectdef>"#;
        assert_eq!(
            first_element(xml, "template").as_deref(),
            Some("scene_minigame")
        );
    }

    #[test]
    fn first_element_does_not_match_a_longer_tag() {
        let xml = "<typex>wrong</typex><type>right</type>";
        assert_eq!(first_element(xml, "type").as_deref(), Some("right"));
    }

    #[test]
    fn first_element_returns_none_when_absent() {
        assert_eq!(first_element("<a/>", "lod1"), None);
    }

    #[test]
    fn resource_files_reads_every_file_attribute() {
        let xml = r#"
            <resources>
              <resource name="m" file="Characters_V2/Male/Torso/a_lod1.mdl" />
              <resource name="t" file="Characters_V2/Male/Torso/Textures/a_C.dds" />
            </resources>"#;
        assert_eq!(
            resource_files(xml),
            vec![
                "Characters_V2/Male/Torso/a_lod1.mdl".to_string(),
                "Characters_V2/Male/Torso/Textures/a_C.dds".to_string(),
            ]
        );
    }

    /// The declared `<lod1>a.lod1</lod1>` must resolve to `a_lod1.mdl`, even when
    /// the on-disk path uses different casing.
    #[test]
    fn declared_models_resolves_lod1_and_fixes_case() {
        let dir = std::env::temp_dir().join(format!("pshome-oobj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Characters_V2/Male/Male01/Torso")).unwrap();
        std::fs::write(
            dir.join("OBJECT.XML"),
            r#"<objectdef><clothing><type>Tors</type><models><model><lod1>Male01_Torso_tshirt.lod1</lod1>
               <lod2>Male01_Torso_tshirt.lod2</lod2></model></models></clothing></objectdef>"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("RESOURCES.XML"),
            r#"<resources>
                 <resource file="Characters_V2/Male/Male01/Torso/Male01_Torso_tshirt_lod1.mdl" />
                 <resource file="Characters_V2/Male/Male01/Torso/Male01_Torso_tshirt_lod2.mdl" />
               </resources>"#,
        )
        .unwrap();
        std::fs::write(dir.join("Characters_V2/Male/Male01/Torso/MALE01_TORSO_TSHIRT_LOD1.MDL"), b"x").unwrap();
        std::fs::write(dir.join("Characters_V2/Male/Male01/Torso/MALE01_TORSO_TSHIRT_LOD2.MDL"), b"y").unwrap();

        let picked = declared_models(&dir).unwrap();
        assert_eq!(picked.len(), 1, "only the declared lod1 should load: {picked:?}");
        assert!(picked[0].to_string_lossy().to_ascii_lowercase().ends_with("lod1.mdl"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_out_path_allows_nested_and_refuses_traversal() {
        let root = Path::new("out");
        assert_eq!(
            safe_out_path(root, "depot/serve/a.vrm").unwrap(),
            Path::new("out/depot/serve/a.vrm")
        );
        assert!(safe_out_path(root, "../Cargo.toml").is_err());
        assert!(safe_out_path(root, "depot/../../etc/passwd").is_err());
        assert!(safe_out_path(root, "C:/Windows/win.ini").is_err());
        assert!(safe_out_path(root, "depot\\..\\x").is_err());
    }

    #[test]
    fn find_subslice_locates_header_terminator() {
        assert_eq!(find_subslice(b"a\r\n\r\nb", b"\r\n\r\n"), Some(1));
        assert_eq!(find_subslice(b"abc", b"\r\n\r\n"), None);
    }

    #[test]
    fn json_error_is_a_single_object() {
        let v: serde_json::Value = serde_json::from_slice(&json_error("boom")).unwrap();
        assert_eq!(v["error"], "boom");
    }

    #[test]
    fn declared_models_rejects_non_clothing_objects() {
        let dir = std::env::temp_dir().join(format!("pshome-noclo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("OBJECT.XML"),
            r#"<objectdef><template type="string">scene_minigame</template></objectdef>"#,
        )
        .unwrap();
        let err = declared_models(&dir).unwrap_err();
        assert!(err.contains("not a clothing object"), "{err}");
        assert!(err.contains("scene_minigame"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `--face` carries the creator's control values straight into the Look.
    #[test]
    fn face_flag_parses_control_pairs() {
        let mut l = textures::Look::default();
        l.take("--face", Some(&"41=-0.5,1=-1".to_string())).unwrap();
        assert_eq!(l.face, vec![(41, -0.5), (1, -1.0)]);
    }

    /// Values are the creator's own units, not normalised: a face-shape grid axis
    /// is authored -50..50 and a race weight 0..100, so 30 is a legal input. Only
    /// something far outside any control's range is a typo.
    #[test]
    fn face_flag_accepts_creator_units() {
        let mut l = textures::Look::default();
        l.take("--face", Some(&"41=-25,106=50".to_string())).unwrap();
        assert_eq!(l.face, vec![(41, -25.0), (106, 50.0)]);
    }

    #[test]
    fn face_flag_rejects_out_of_range_and_malformed() {
        let mut l = textures::Look::default();
        assert!(l.take("--face", Some(&"41=500".to_string())).is_err());
        assert!(l.take("--face", Some(&"41=NaN".to_string())).is_err());
        assert!(l.take("--face", Some(&"41".to_string())).is_err());
        assert!(l.take("--face", Some(&"x=1".to_string())).is_err());
    }

    /// Two argument slots can carry the same morph hash (the male set has
    /// 87C1FC51 at slots 9 and 279); both must agree, or one overwrites the other
    /// and the exported weight is arbitrary.
    #[test]
    fn duplicate_morph_hashes_agree() {
        use pshome_format::face_eval::{FaceEval, Sex};
        let mut f = FaceEval::new(Sex::Male);
        for i in 1..=8 {
            f.set_scalar(i, 1.0);
        }
        f.evaluate(Sex::Male);
        let mut seen: std::collections::HashMap<u32, f32> = Default::default();
        for (h, w) in f.outputs() {
            if let Some(prev) = seen.insert(h, w) {
                assert!((prev - w).abs() < 1e-6, "hash {h:08X}: {prev} vs {w}");
            }
        }
    }
