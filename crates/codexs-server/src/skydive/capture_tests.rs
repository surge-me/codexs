//! `skydive::capture` 的单元测试（由 `capture.rs` 以 `#[path]` 引入）。

use super::*;

#[test]
fn sender_report_maps_rtp_ticks_to_capture_ntp_ms() {
    let clock = CaptureClock::new();
    let secs = 4_007_383_575u64;
    // 小数部分取 0.5 秒（1<<31），换算无舍入歧义。
    clock.on_sender_report(7, (secs << 32) | (1u64 << 31), 1_000_000);
    let base = 4_007_383_575_500i64;
    assert_eq!(clock.sender_clock(), Some((7, base, 1_000_000)));
    assert_eq!(clock.capture_ntp_ms(1_000_000), Some(base));
    assert_eq!(clock.capture_ntp_ms(1_000_000 + 1500), Some(base + 17));
    assert_eq!(clock.capture_ntp_ms(1_000_000 + 450), Some(base + 5));
    // 四舍五入：-1500 tick = -16.667ms → -17；-450 tick = -5.0ms 整 → -5。
    assert_eq!(clock.capture_ntp_ms(1_000_000 - 1500), Some(base - 17));
    assert_eq!(clock.capture_ntp_ms(1_000_000 - 450), Some(base - 5));
}

#[test]
fn candidate_pair_covers_client_picture_id_phases() {
    // 2026-12-28 02:01:57 会话（SR 小数 0.369）：base=round=…824，客户端 Picture ID 命中 base+1（…825）。
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 17_211_704_272_187_051_919, 1_194_949_478);
    assert_eq!(clock.capture_ntp_ms(1_195_017_068), Some(4_007_412_184_824));
    assert_eq!(clock.capture_ntp_ms(1_195_020_038), Some(4_007_412_184_857));
    assert_eq!(clock.capture_ntp_ms(1_195_023_098), Some(4_007_412_184_891));
    // 2026-12-28 01:30:16 会话（SR 小数 0.803）：base=round=…857，客户端 Picture ID 命中 base。
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 17_211_696_096_611_293_816, 776_228_699);
    assert_eq!(clock.capture_ntp_ms(776_256_419), Some(4_007_410_280_857));
    // 2026-12-27 23:29 会话（SR 小数 0.166）：base=…609/…626；同一轮 clear 命中 base+1（…610）、ink 命中 base（…626）。
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 17_211_664_692_941_560_936, 2_068_605_548);
    assert_eq!(clock.capture_ntp_ms(2_068_677_278), Some(4_007_402_969_609));
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 17_211_664_696_472_024_054, 2_068_679_528);
    assert_eq!(clock.capture_ntp_ms(2_068_678_808), Some(4_007_402_969_626));
}

#[test]
fn rtp_wraparound_keeps_delta_signed() {
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 100u64 << 32, 0xFFFF_FF00);
    // 512 tick 后越过 u32 回绕：512 / 90000 * 1000 = 5.69 → 6 ms。
    assert_eq!(clock.capture_ntp_ms(0x0000_0100), Some(100_000 + 6));
}

#[test]
fn latest_capture_needs_both_sender_report_and_video_frame() {
    let clock = CaptureClock::new();
    assert_eq!(clock.latest_capture_ntp_ms(), None);
    assert_eq!(clock.capture_ntp_ms(123), None);

    clock.on_video_rtp(1500);
    assert_eq!(clock.latest_capture_ntp_ms(), None);

    clock.on_sender_report(3, 200u64 << 32, 3000);
    assert_eq!(clock.latest_capture_ntp_ms(), Some(200_000 - 17));
    assert_eq!(clock.video_frames(), 1);

    // 同一帧的多个分片时间戳相同：只计一帧。
    clock.on_video_rtp(1500);
    assert_eq!(clock.video_frames(), 1);
    clock.on_video_rtp(3000);
    assert_eq!(clock.video_frames(), 2);
    assert_eq!(clock.latest_capture_ntp_ms(), Some(200_000));
}

#[test]
fn fractional_sender_report_ms_is_preserved() {
    // 2026-12-28 真机实测：SR ntp_time=17211586114889480308（整毫秒截断为 …433，实际 …433.723ms）、
    // rtp_time=3117985935。客户端抓拍队列里的 Picture ID：rtp 3117969735 → …254、
    // 3118057755 → …232、3118060725 → …265。截断 SR 小数会全部少 1ms。
    let clock = CaptureClock::new();
    clock.on_sender_report(1_068_105_259, 17_211_586_114_889_480_308, 3_117_985_935);
    assert_eq!(
        clock.sender_clock(),
        Some((1_068_105_259, 4_007_384_673_433, 3_117_985_935))
    );
    assert_eq!(clock.capture_ntp_ms(3_117_969_735), Some(4_007_384_673_254));
    assert_eq!(clock.capture_ntp_ms(3_118_057_755), Some(4_007_384_674_232));
    assert_eq!(clock.capture_ntp_ms(3_118_060_725), Some(4_007_384_674_265));
}

#[test]
fn audio_sender_report_does_not_override_video_mapping() {
    let clock = CaptureClock::new();
    clock.set_video_ssrc(7);
    clock.on_sender_report(7, 100u64 << 32, 90_000);
    clock.on_video_rtp(90_000 + 900);
    assert_eq!(clock.latest_capture_ntp_ms(), Some(100_010));

    // 音频轨（其它 SSRC、48 kHz 时钟）的 SR 不能覆盖视频（90 kHz）映射，也不计入 SR 条数。
    clock.on_sender_report(9, 200u64 << 32, 48_000);
    assert_eq!(clock.sender_clock(), Some((7, 100_000, 90_000)));
    assert_eq!(clock.latest_capture_ntp_ms(), Some(100_010));
    assert_eq!(clock.sender_reports(), 1);
}

#[test]
fn newer_sender_report_replaces_mapping() {
    let clock = CaptureClock::new();
    clock.on_sender_report(1, 100u64 << 32, 90_000);
    clock.on_video_rtp(90_000 + 900);
    assert_eq!(clock.latest_capture_ntp_ms(), Some(100_010));

    clock.on_sender_report(1, 200u64 << 32, 180_000);
    assert_eq!(clock.sender_clock(), Some((1, 200_000, 180_000)));
    // 旧帧时间戳相对新 SR 落在过去：90900 - 180000 = -89100 tick = -990 ms。
    assert_eq!(clock.latest_capture_ntp_ms(), Some(199_010));
}
