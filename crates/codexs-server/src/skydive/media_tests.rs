//! `skydive::media` 的单元测试（由 `media.rs` 以 `#[path]` 引入）。

use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod};
use openh264::formats::YUVBuffer;
use opus::{Application, Bitrate, Channels, Encoder as OpusEncoder};

use super::*;

/// 每帧拆成若干 RTP 载荷（已去掉 Annex-B 起始码）。
type FramePayloads = Vec<Vec<u8>>;

fn strip_start_code(nal: &[u8]) -> &[u8] {
    if let Some(rest) = nal.strip_prefix(&[0, 0, 0, 1]) {
        rest
    } else if let Some(rest) = nal.strip_prefix(&[0, 0, 1]) {
        rest
    } else {
        nal
    }
}

fn test_h264_encoder() -> Encoder {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(2_000_000))
        .max_frame_rate(FrameRate::from_hz(10.0))
        .skip_frames(false)
        .scene_change_detect(false)
        .intra_frame_period(IntraFramePeriod::from_num_frames(30));
    Encoder::with_api_config(openh264::OpenH264API::from_source(), config)
        .expect("openh264 encoder")
}

fn encode_h264_frames(width: usize, height: usize, count: usize) -> Vec<FramePayloads> {
    let mut encoder = test_h264_encoder();
    let mut frames = Vec::with_capacity(count);
    for index in 0..count {
        let luma_size = width * height;
        let mut yuv = vec![0u8; luma_size * 3 / 2];
        for (row, line) in yuv[..luma_size].chunks_mut(width).enumerate() {
            for (col, pixel) in line.iter_mut().enumerate() {
                *pixel = ((col * 3 + row * 5 + index * 41) % 200 + 20) as u8;
            }
        }
        yuv[luma_size..].fill(128);
        let source = YUVBuffer::from_vec(yuv, width, height);
        let bitstream = encoder.encode(&source).expect("encode h264 frame");
        let annexb = bitstream.to_vec();
        let payloads = openh264::nal_units(&annexb)
            .map(strip_start_code)
            .filter(|nal| !nal.is_empty())
            .map(<[u8]>::to_vec)
            .collect();
        frames.push(payloads);
    }
    frames
}

fn encode_opus_packets(count: usize) -> Vec<Vec<u8>> {
    let mut encoder =
        OpusEncoder::new(48_000, Channels::Mono, Application::Voip).expect("opus encoder");
    encoder
        .set_bitrate(Bitrate::Bits(64_000))
        .expect("opus bitrate");
    let mut packets = Vec::with_capacity(count);
    for index in 0..count {
        let pcm: Vec<i16> = (0..960)
            .map(|sample| {
                let position = (index * 960 + sample) as f32 / 48_000.0;
                ((position * 440.0 * std::f32::consts::TAU).sin() * 16_000.0) as i16
            })
            .collect();
        packets.push(encoder.encode_vec(&pcm, 4_000).expect("encode opus packet"));
    }
    packets
}

#[test]
fn h264_single_nals_decode_to_jpeg_frame() {
    let frames = encode_h264_frames(320, 240, 2);
    let store = MediaStore::new();
    assert!(store.latest_frame().is_none());
    for payloads in &frames {
        for payload in payloads {
            store.push_h264_rtp_payload(payload);
        }
    }
    let frame = store.latest_frame().expect("latest frame");
    assert!(frame.ntp_ms > 0.0);
    assert!(frame.jpeg.starts_with(&[0xFF, 0xD8]));
    let decoded = image::load_from_memory(&frame.jpeg).expect("decode jpeg");
    assert_eq!((decoded.width(), decoded.height()), (320, 240));
    let stats = store.stats();
    assert_eq!(stats.frames_decoded, 2);
    assert_eq!(stats.frames_stored, 2);
    assert_eq!(stats.decode_errors, 0);
}

#[test]
fn h264_stap_a_and_fu_a_reassemble_to_frame() {
    let frames = encode_h264_frames(320, 240, 1);
    let payloads = &frames[0];
    let sps = payloads
        .iter()
        .find(|payload| payload[0] & 0x1F == 7)
        .expect("sps");
    let pps = payloads
        .iter()
        .find(|payload| payload[0] & 0x1F == 8)
        .expect("pps");
    let idr = payloads
        .iter()
        .find(|payload| payload[0] & 0x1F == 5)
        .expect("idr");

    let mut stap_a = vec![0x78u8];
    stap_a.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    stap_a.extend_from_slice(sps);
    stap_a.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    stap_a.extend_from_slice(pps);

    let store = MediaStore::new();
    store.push_h264_rtp_payload(&stap_a);

    let nal_header = idr[0];
    let body = &idr[1..];
    let chunk = 300;
    let mut offset = 0;
    while offset < body.len() {
        let end = (offset + chunk).min(body.len());
        let mut fragment = vec![(nal_header & 0xE0) | 28];
        let mut fu_header = nal_header & 0x1F;
        if offset == 0 {
            fu_header |= 0x80;
        }
        if end == body.len() {
            fu_header |= 0x40;
        }
        fragment.push(fu_header);
        fragment.extend_from_slice(&body[offset..end]);
        store.push_h264_rtp_payload(&fragment);
        offset = end;
    }

    let frame = store.latest_frame().expect("frame from stap-a and fu-a");
    let decoded = image::load_from_memory(&frame.jpeg).expect("decode jpeg");
    assert_eq!((decoded.width(), decoded.height()), (320, 240));
    let stats = store.stats();
    assert_eq!(stats.frames_decoded, 1);
    assert_eq!(stats.frames_stored, 1);
    assert_eq!(stats.decode_errors, 0);
    // 解码帧尺寸来自 H.264 解码结果（送检视频帧的像素尺寸），供 `frame_size()` 与 `model_request` 日志使用。
    assert_eq!(store.frame_size(), Some((320, 240)));
}

#[test]
fn sample_frames_respects_interval_limit_and_order() {
    let store = MediaStore::new();
    assert!(store.sample_frames(100, 4).is_empty());
    for index in 0..6 {
        store.store_frame_at(vec![0xFF, 0xD8, index as u8], index as f64 * 100.0, 0, 0);
    }
    let picked = store.sample_frames(150, 3);
    let times: Vec<f64> = picked.iter().map(|frame| frame.ntp_ms).collect();
    assert_eq!(times, vec![100.0, 300.0, 500.0]);

    assert!(store.sample_frames(0, 0).is_empty());

    let all = store.sample_frames(10_000, 10);
    assert_eq!(all.len(), 6);
    assert_eq!(all[0].ntp_ms, 0.0);
    assert_eq!(all[5].ntp_ms, 500.0);

    let newest = store.sample_frames(0, 2);
    let times: Vec<f64> = newest.iter().map(|frame| frame.ntp_ms).collect();
    assert_eq!(times, vec![400.0, 500.0]);
}

#[test]
fn frame_ring_keeps_latest_64() {
    let store = MediaStore::new();
    for index in 0..70 {
        store.store_frame_at(vec![0xFF, 0xD8, index as u8], index as f64, 0, 0);
    }
    assert_eq!(store.stats().frames_stored, 64);
    let all = store.sample_frames(0, 100);
    assert_eq!(all.len(), 64);
    assert_eq!(all.first().expect("oldest").ntp_ms, 6.0);
    assert_eq!(all.last().expect("newest").ntp_ms, 69.0);
    assert_eq!(store.latest_frame().expect("latest").ntp_ms, 69.0);
}

#[test]
fn frame_size_tracks_newest_frame_dimensions() {
    let store = MediaStore::new();
    assert_eq!(store.frame_size(), None);
    store.store_frame_at(vec![0xFF, 0xD8, 0], 0.0, 1504, 846);
    assert_eq!(store.frame_size(), Some((1504, 846)));
    store.store_frame_at(vec![0xFF, 0xD8, 1], 100.0, 1280, 720);
    assert_eq!(store.frame_size(), Some((1280, 720)));
}

#[test]
fn opus_packets_decode_to_wav_and_clear() {
    let packets = encode_opus_packets(5);
    let store = MediaStore::new();
    for packet in &packets[..4] {
        store.push_opus_packet(packet);
    }
    assert!(store.take_audio_wav().is_none());
    assert_eq!(store.stats().audio_samples, 3_840);

    store.push_opus_packet(&packets[4]);
    assert_eq!(store.stats().audio_samples, 4_800);
    let wav = store.take_audio_wav().expect("wav");
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(wav.len(), 44 + 4_800 * 2);
    assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
    assert_eq!(
        u32::from_le_bytes(wav[40..44].try_into().unwrap()),
        4_800 * 2
    );
    assert_eq!(store.stats().audio_samples, 0);
    assert!(store.take_audio_wav().is_none());

    for packet in &packets {
        store.push_opus_packet(packet);
    }
    assert_eq!(store.stats().audio_samples, 4_800);
    store.clear_audio();
    assert_eq!(store.stats().audio_samples, 0);
    assert!(store.take_audio_wav().is_none());
}

#[test]
fn audio_buffer_caps_at_30_seconds() {
    let packets = encode_opus_packets(1_505);
    let store = MediaStore::new();
    for packet in &packets {
        store.push_opus_packet(packet);
    }
    let stats = store.stats();
    assert_eq!(stats.audio_samples, 1_440_000);
    assert_eq!(stats.audio_samples, MAX_AUDIO_SAMPLES as u64);
    assert_eq!(stats.decode_errors, 0);
}

fn speech_frames(ms: usize) -> Vec<i16> {
    let samples = 48_000 * ms / 1000;
    (0..samples)
        .map(|index| {
            let position = index as f32 / 48_000.0;
            ((position * 440.0 * std::f32::consts::TAU).sin() * 8_000.0) as i16
        })
        .collect()
}

fn silence_frames(ms: usize) -> Vec<i16> {
    vec![0i16; 48_000 * ms / 1000]
}

/// 把任意 PCM 按 960 样本（20ms）切帧编码成 Opus 包。
fn encode_opus_samples(samples: &[i16]) -> Vec<Vec<u8>> {
    let mut encoder =
        OpusEncoder::new(48_000, Channels::Mono, Application::Voip).expect("opus encoder");
    encoder
        .set_bitrate(Bitrate::Bits(64_000))
        .expect("opus bitrate");
    samples
        .chunks(960)
        .map(|chunk| {
            let mut pcm = chunk.to_vec();
            pcm.resize(960, 0);
            encoder.encode_vec(&pcm, 4_000).expect("encode opus packet")
        })
        .collect()
}

#[test]
fn voice_detector_triggers_on_speech_then_silence() {
    let mut vad = VoiceDetector::default();
    let mut pcm_len = 0usize;
    let mut ended = 0usize;
    for _ in 0..50 {
        pcm_len += 960;
        if vad.process(&silence_frames(20), pcm_len) {
            ended += 1;
        }
    }
    assert!(!vad.active);
    assert!(vad.take().is_none());
    for _ in 0..25 {
        pcm_len += 960;
        if vad.process(&speech_frames(20), pcm_len) {
            ended += 1;
        }
    }
    assert!(vad.active);
    for _ in 0..70 {
        pcm_len += 960;
        if vad.process(&silence_frames(20), pcm_len) {
            ended += 1;
        }
    }
    assert_eq!(ended, 1);
    let utterance = vad.take().expect("utterance");
    // 起音 60ms + 说话 440ms + 句尾静音 1200ms = 1700ms。
    assert!(
        (1_600..=1_800).contains(&utterance.duration_ms),
        "duration_ms={}",
        utterance.duration_ms
    );
    assert!(vad.take().is_none());
}

#[test]
fn voice_detector_waits_for_1200ms_silence_before_ending() {
    let mut vad = VoiceDetector::default();
    let mut pcm_len = 0usize;
    for _ in 0..15 {
        pcm_len += 960;
        vad.process(&speech_frames(20), pcm_len);
    }
    assert!(vad.active);
    // 静音 1100ms（55 帧）还不算句尾（旧值 600ms 会提前切句）。
    for _ in 0..55 {
        pcm_len += 960;
        assert!(!vad.process(&silence_frames(20), pcm_len));
    }
    assert!(vad.take().is_none());
    // 再 100ms 达到 1200ms 才结束。
    let mut ended = false;
    for _ in 0..5 {
        pcm_len += 960;
        if vad.process(&silence_frames(20), pcm_len) {
            ended = true;
        }
    }
    assert!(ended);
    assert!(vad.take().is_some());
}

#[test]
fn voice_detector_ignores_short_clicks() {
    let mut vad = VoiceDetector::default();
    let mut pcm_len = 0usize;
    for _ in 0..10 {
        pcm_len += 960;
        vad.process(&silence_frames(20), pcm_len);
    }
    // 单帧 20ms 响声不足起音 60ms。
    pcm_len += 960;
    assert!(!vad.process(&speech_frames(20), pcm_len));
    pcm_len += 960;
    assert!(!vad.process(&silence_frames(20), pcm_len));
    assert!(!vad.active);
    assert!(vad.take().is_none());
}

#[test]
fn voice_detector_adapts_noise_floor_below_speech_threshold() {
    let mut vad = VoiceDetector::default();
    // 低幅稳态噪声 RMS = 200（低于说话下限 350）：不触发，噪声底向其靠拢。
    let noise: Vec<i16> = (0..960)
        .map(|index| if index % 2 == 0 { 200 } else { -200 })
        .collect();
    let mut pcm_len = 0usize;
    let mut ended = 0usize;
    for _ in 0..200 {
        pcm_len += 960;
        if vad.process(&noise, pcm_len) {
            ended += 1;
        }
    }
    assert_eq!(ended, 0);
    assert!(!vad.active);
    assert!(
        vad.noise_floor > 150.0 && vad.noise_floor <= 210.0,
        "noise_floor={}",
        vad.noise_floor
    );
    // 噪声底抬高后，正常说话（RMS ≈ 5600）仍能触发。
    for _ in 0..5 {
        pcm_len += 960;
        vad.process(&speech_frames(20), pcm_len);
    }
    assert!(vad.active);
}

#[test]
fn voice_utterance_triggers_after_speech_and_silence() {
    let store = MediaStore::new();
    let mut pcm = silence_frames(300);
    pcm.extend(speech_frames(400));
    pcm.extend(silence_frames(1_300));
    for packet in encode_opus_samples(&pcm) {
        store.push_opus_packet(&packet);
    }
    let stats = store.stats();
    assert!(stats.voice_utterances >= 1, "stats={stats:?}");
    assert!(stats.audio_packets > 0);
    let utterance = store.take_voice_utterance().expect("utterance");
    // 起音 60ms + 说话 340ms + 句尾静音 1200ms = 1600ms。
    assert!(
        (1_500..=1_700).contains(&utterance.duration_ms),
        "duration_ms={}",
        utterance.duration_ms
    );
    assert!(store.take_voice_utterance().is_none());
    let wav = store.take_audio_wav().expect("wav");
    // 句尾 1200ms 静音只保留 200ms：300ms 预卷 + 400ms 语音 + 200ms 尾 + 句后 100ms ≈ 1000ms。
    let samples = (wav.len() - 44) / 2;
    assert!(
        (43_200..=50_400).contains(&samples),
        "wav samples={samples}"
    );
    assert_eq!(store.stats().audio_samples, 0);
}

#[test]
fn voice_timeout_ends_utterance_without_silence_frames() {
    let store = MediaStore::new();
    for packet in encode_opus_samples(&speech_frames(300)) {
        store.push_opus_packet(&packet);
    }
    assert!(store.take_voice_utterance().is_none());
    std::thread::sleep(VOICE_SILENCE_TIMEOUT + std::time::Duration::from_millis(50));
    store.poll_voice_timeout();
    let utterance = store
        .take_voice_utterance()
        .expect("utterance after timeout");
    assert!(
        utterance.duration_ms >= 280,
        "duration_ms={}",
        utterance.duration_ms
    );
}

#[test]
fn voice_timeout_trims_preroll_and_tail_silence() {
    let store = MediaStore::new();
    // 先灌 2 秒静音再说话、句尾不再来帧：超时结束也要裁剪，WAV 只含 300ms 预卷 + 本句，
    // 而不是把起音前的整段静音缓冲都送给 ASR。
    let mut pcm = silence_frames(2_000);
    pcm.extend(speech_frames(300));
    for packet in encode_opus_samples(&pcm) {
        store.push_opus_packet(&packet);
    }
    assert!(store.take_voice_utterance().is_none());
    std::thread::sleep(VOICE_SILENCE_TIMEOUT + std::time::Duration::from_millis(50));
    store.poll_voice_timeout();
    assert!(store.take_voice_utterance().is_some());
    let wav = store.take_audio_wav().expect("wav after timeout");
    let samples = (wav.len() - 44) / 2;
    // 预卷 300ms（14,400）+ 本句 300ms（14,400）≈ 28,800 样本；未裁剪时是 110,400 样本（2.3s）。
    assert!(
        (28_800..=30_000).contains(&samples),
        "wav samples={samples}"
    );
}

#[test]
fn clear_audio_resets_voice_state() {
    let store = MediaStore::new();
    let mut pcm = speech_frames(300);
    pcm.extend(silence_frames(1_300));
    for packet in encode_opus_samples(&pcm) {
        store.push_opus_packet(&packet);
    }
    assert!(store.take_voice_utterance().is_some());
    for packet in encode_opus_samples(&speech_frames(100)) {
        store.push_opus_packet(&packet);
    }
    store.clear_audio();
    assert!(store.take_voice_utterance().is_none());
    assert!(store.take_audio_wav().is_none());
    assert_eq!(store.stats().audio_samples, 0);
    // clear 之后能再次检测。
    let mut again = speech_frames(300);
    again.extend(silence_frames(1_300));
    for packet in encode_opus_samples(&again) {
        store.push_opus_packet(&packet);
    }
    assert!(store.take_voice_utterance().is_some());
}

#[test]
fn malformed_payloads_increment_decode_errors_without_panic() {
    let store = MediaStore::new();
    assert_eq!(store.stats(), MediaStats::default());

    store.push_h264_rtp_payload(&[0x65]);
    store.push_h264_rtp_payload(&[0x78, 0x00, 0x10, 0x67]);
    store.push_opus_packet(&[0xFF]);
    store.push_h264_rtp_payload(&[]);
    store.push_opus_packet(&[]);

    let stats = store.stats();
    assert_eq!(stats.decode_errors, 3);
    assert_eq!(stats.frames_decoded, 0);
    assert_eq!(stats.frames_stored, 0);
    assert_eq!(stats.audio_samples, 0);
    assert!(store.latest_frame().is_none());
}

#[test]
fn jpeg_quality_is_85() {
    assert_eq!(JPEG_QUALITY, 85);
}

#[test]
fn frame_fresh_tracks_recent_decoded_frame() {
    let store = MediaStore::new();
    assert!(
        !store.frame_fresh(Duration::from_secs(2)),
        "尚无解码帧不新鲜"
    );
    let frames = encode_h264_frames(320, 240, 1);
    for payload in &frames[0] {
        store.push_h264_rtp_payload(payload);
    }
    assert!(
        store.frame_fresh(Duration::from_secs(1)),
        "刚解码的帧应新鲜（≥1s 窗口，不依赖 1ms 精度）"
    );
    std::thread::sleep(Duration::from_millis(5));
    assert!(
        !store.frame_fresh(Duration::ZERO),
        "0ms 窗口应判过期（不依赖 1ms 定时精度）"
    );
    store.store_frame_at(vec![0xFF, 0xD8, 0], 1.0, 0, 0);
    assert!(store.frame_fresh(Duration::from_secs(1)));
}
