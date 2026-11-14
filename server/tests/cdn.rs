#[path = "../src/cdn.rs"]
mod cdn;

use cdn::cdn_relative_path;

#[test]
fn matches_manifest_inventory_and_known_example() {
    let cases = [
        ("ss/adv/adveffect0001.assetbundle", "ss/adv/6ed7b99a545d8bdba0ae4153e7c590270accc9384569e807a465712a13ccb7cf.assetbundle"),
        ("ss/adv/adveffect0067.assetbundle", "ss/adv/e1bb1315c05c678670166ba98b4ae05f4dcdacf6fd1af112a047a5a41f5722eb.assetbundle"),
        ("ui/fairy/rise_anim.assetbundle", "ui/fairy/57a0bb81b0f99b12e76520b8e0a3553d0abefcc6f6275bbf9fe17f5669724aac.assetbundle"),
        ("ui/quest/event/score_challenge_event/background/sc_background_filter_05.assetbundle", "ui/quest/event/score_challenge_event/background/3188a1fb6718f7dd31195aad0e1a801b467b4693c51c3e0496d17e4ecab89766.assetbundle"),
        ("battle/screen_effect/boss_cutin.assetbundle", "battle/screen_effect/6c24169b8221d14074f39da355a03c63c0b60fe61dc8afc906bb8909865fd494.assetbundle"),
        ("ui/tutorial/tutorial_mask_27.assetbundle", "ui/tutorial/0dcd8756bdc92d6de46259199e6df988aec0009ed8a3cec951f4b9b30a4d19dd.assetbundle"),
        ("ui/equip/effect.assetbundle", "ui/equip/0968e368fc7e9d1e35c2d535fd6947a93323f48b89f3b5465a04300135929522.assetbundle"),
        ("ss/adv/adveffect0031.assetbundle", "ss/adv/cc9051b857c3ce608feffa54f127d227b0e9be093404e797d6a0f14b322f3861.assetbundle"),
        ("ss/npc_scene/npc_scene_anime_0102.assetbundle", "ss/npc_scene/05dde90a1be01833003e9f775e3943a15db644a2c6f9b91881eb1576d5c1c0f7.assetbundle"),
        ("ui/reborn/reborn_anim.assetbundle", "ui/reborn/c00d1b2d10fb7b9690b0dd2f59f8eb69cacdcbb01a730ff01fb1c5ac7fa17c29.assetbundle"),
        ("ss/adv/adveffect0023.assetbundle", "ss/adv/415d017228653a3ee510a38ba6e8f03879a205157f0de5305383246283569610.assetbundle"),
        ("ss/npc_scene/npc_scene_anime_0301.assetbundle", "ss/npc_scene/4f3d9311f2850423f38cb5c5065f935774ce9b7465e5143a3f6ca14108b3836e.assetbundle"),
        ("ui/battle/result/beast/animation.assetbundle", "ui/battle/result/beast/fd77048f4ecc1544df7ea6c62688481b04044e8f7d1b4e1727b016bec66231a5.assetbundle"),
        ("ui/gacha/anim.assetbundle", "ui/gacha/700bb31a9d8e937a2cc53ed10a2cb3293afc69957526300a0582aa29e550fbd4.assetbundle"),
        ("ss/reborn/effect_2.assetbundle", "ss/reborn/a05a971ddc47610f312d7bf641f58cf0b4490367e85db2ec50e6fccb7b69cd97.assetbundle"),
        ("ss/adv/adveffect0032.assetbundle", "ss/adv/da1d224a9cfe7d57bd5d9397ee755b34176e7466ba6c996191d6d8d2765c1c79.assetbundle"),
        ("battle/screen_effect/burst_cutin/3.assetbundle", "battle/screen_effect/burst_cutin/b7d95798422b62dc99e2edc4884175fb98418688437b7575958d4aa1b4033d8e.assetbundle"),
        ("battle/screen_effect/burst_cutin/4.assetbundle", "battle/screen_effect/burst_cutin/50f5bdae76a5b01587cf10b238b4697b9886920afd862ad87ebb127a11144682.assetbundle"),
        ("battle/screen_effect/burst_cutin/1.assetbundle", "battle/screen_effect/burst_cutin/1c8c963337e95e50c8c3e10451dfda39096c7223b653f2205801396d668e7c9e.assetbundle"),
        ("ss/adv/adveffect0006.assetbundle", "ss/adv/4452ca90f380d6b81d08385e3a0eb9386539a7bb8a79ea21810276f0a105ef03.assetbundle"),
        ("ss/adv/adveffect0046.assetbundle", "ss/adv/19f06192c333bbb937032675a7b00d3c30de5ff51833528c8e3ad76e678dba6d.assetbundle"),
        ("battle/screen_effect/burst_cutin/5.assetbundle", "battle/screen_effect/burst_cutin/d46c20ef6a559cbf4d2cd444c99592b5915e35aa9fa24e786f997f862c713fde.assetbundle"),
    ];

    for (input, expected) in cases {
        assert_eq!(cdn_relative_path(input).as_deref(), Ok(expected), "{input}");
    }
    assert_eq!(
        cdn_relative_path("example.assetbundle").as_deref(),
        Ok("242eb514386512c0c6fa41bb13c5fc30b937ccc899152fad372477242fc71014.assetbundle")
    );
}

#[test]
fn rejects_paths_that_could_escape_or_change_url_structure() {
    for path in [
        "",
        "/absolute.assetbundle",
        "C:/absolute.assetbundle",
        "../outside.assetbundle",
        "a/../outside.assetbundle",
        "a/./file.assetbundle",
        "a//file.assetbundle",
        "a/",
        "a\\file.assetbundle",
        "a/file?query",
        "a/file#fragment",
        "a/%2e%2e/file",
        "a/file\nname",
    ] {
        assert!(cdn_relative_path(path).is_err(), "accepted {path:?}");
    }
}

#[test]
fn hashes_only_the_basename_and_preserves_extension_and_directory() {
    let hashed = "242eb514386512c0c6fa41bb13c5fc30b937ccc899152fad372477242fc71014";
    assert_eq!(
        cdn_relative_path("example.assetbundle").unwrap(),
        format!("{hashed}.assetbundle")
    );
    assert_eq!(
        cdn_relative_path("nested/example.assetbundle").unwrap(),
        format!("nested/{hashed}.assetbundle")
    );
    assert_eq!(
        cdn_relative_path("nested/example.bundle").unwrap(),
        format!("nested/{hashed}.bundle")
    );
}
