//! Skydive 媒体存储：H.264 RTP 载荷解码为 JPEG 帧环形缓冲，Opus RTP 载荷解码为
//! 48kHz 单声道 PCM 缓冲（上限 30 秒）。
//!
//! 依赖源码结论（webrtc-rs 0.17.5）：
//! - `webrtc::rtp::codecs::h264::H264Packet::depacketize` 输出 Annex-B（带起始码）；
//!   单 NAL 与 STAP-A 立即返回，FU-A 仅结束分片返回完整 NAL，中间分片返回空。
//! - `webrtc::rtp::codecs::opus::OpusPacket::depacketize` 是纯透传（空载荷报短包）。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use openh264::decoder::{DecodedYUV, Decoder as H264Decoder};
use openh264::formats::YUVSource;
use opus::{Channels, Decoder as OpusDecoder};
use tokio::sync::Notify;
use webrtc::rtp::codecs::h264::{H264Packet, STAPA_NALU_TYPE};
use webrtc::rtp::codecs::opus::OpusPacket;
use webrtc::rtp::packetizer::Depacketizer;

use crate::skydive::model::wav_from_pcm;

/// 视频环形缓冲保留的最大帧数。
pub const MAX_STORED_FRAMES: usize = 64;
/// 音频缓冲采样率（Opus 固定 48kHz）。
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
/// 音频缓冲上限：30 秒 = 1,440,000 样本。
pub const MAX_AUDIO_SAMPLES: usize = 1_440_000;
/// `take_audio_wav` 的最小样本数：100ms = 4,800 样本。
pub const MIN_AUDIO_SAMPLES: usize = 4_800;
/// JPEG 编码质量。
const JPEG_QUALITY: u8 = 85;
/// Opus 单包解码输出上限：120ms = 5,760 样本。
const MAX_OPUS_FRAME_SAMPLES: usize = 5_760;
/// FU-A 未出帧累计字节上限：超过则重建 `H264Packet` 并计 `decode_errors`。
pub const MAX_FUA_PENDING_BYTES: usize = 4 * 1024 * 1024;
/// H.264 FU-A 分片 NAL 类型（RFC 6184）。
const FUA_NALU_TYPE: u8 = 28;

/// 语音活动检测（VAD）：起音确认 60ms（48kHz 下 2,880 样本）超过阈值才算一句开始。
const VOICE_ONSET_SAMPLES: u64 = 2_880;
/// 句尾静音 1200ms（57,600 样本）低于阈值算一句结束（避免一句话被切成多句触发多轮）。
const VOICE_SILENCE_END_SAMPLES: u64 = 57_600;
/// 句尾无音频超时：超过 1200ms 没收到任何音频帧也结束本句（兼容客户端句尾停发）。
pub const VOICE_SILENCE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1200);
/// 句首预卷 300ms（14,400 样本）：句尾裁剪时保留起音前的这段，避免吞掉句首辅音。
const VOICE_PREROLL_SAMPLES: usize = 14_400;
/// 句尾保留 200ms（9,600 样本）：句尾静音检测要等 1200ms，但送给 ASR 的音频只保留最后 200ms，减少静音与耗时。
const VOICE_TAIL_SAMPLES: usize = 9_600;
/// 单句最长 20s（960,000 样本）：超长强制切句（下一帧起重新计起音）。
const VOICE_MAX_UTTERANCE_SAMPLES: u64 = 960_000;
/// 说话阈值下限：RMS 350（16-bit 满幅 32768，约 -39 dBFS）。
const VOICE_MIN_RMS: f64 = 350.0;
/// 说话阈值 = 噪声底 × 该倍数。
const VOICE_NOISE_RATIO: f64 = 3.0;
/// 噪声底下限与慢速自适应系数（只在非说话段更新；初值取第一帧 RMS）。
const VOICE_NOISE_FLOOR_MIN: f64 = 20.0;
const VOICE_NOISE_ALPHA: f64 = 0.05;

/// 解码后的一帧 JPEG 与采集时间（Unix 毫秒）。
#[derive(Clone, Debug)]
pub struct Frame {
    pub jpeg: Arc<Vec<u8>>,
    pub ntp_ms: f64,
    /// 解码后图像尺寸（像素），即送检视频帧的宽高（2026-12-28 真机 1024×576 = Screen，不是 inspect 1504×846）。
    pub width: u32,
    pub height: u32,
}

/// 媒体存储统计读数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaStats {
    /// 累计成功解码出的帧数（含已被环形缓冲淘汰的）。
    pub frames_decoded: u64,
    /// 环形缓冲当前保留的帧数（≤64）。
    pub frames_stored: u64,
    /// PCM 缓冲当前保留的样本数（≤1,440,000）。
    pub audio_samples: u64,
    /// 累计成功解码的 Opus 音频包数。
    pub audio_packets: u64,
    /// 累计检测到的语音句数（VAD 句尾）。
    pub voice_utterances: u64,
    /// 累计解包/解码/编码错误数。
    pub decode_errors: u64,
}

/// 一句语音的检测结果：样本数（含起音与句尾静音）、毫秒时长与说话段平均 RMS（诊断用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceUtterance {
    pub samples: u64,
    pub duration_ms: u64,
    pub speech_rms: u32,
}

/// 基于帧 RMS 能量的语音活动检测（VAD）：空闲 → 起音（60ms）→ 说话 → 句尾静音（1200ms）→ 一句结束。
#[derive(Debug)]
struct VoiceDetector {
    noise_floor: f64,
    onset_samples: u64,
    silence_samples: u64,
    utterance_samples: u64,
    active: bool,
    /// 一句已结束、等待 watcher 取走。
    ready: bool,
    /// 句尾裁剪位置：预卷起点相对缓冲头的样本数。
    trim_front: usize,
    /// 句尾裁剪：句尾静音里只保留 [`VOICE_TAIL_SAMPLES`]，其余从缓冲尾截掉。
    tail_drop: usize,
    /// 本句说话段（含起音）的 RMS 加权和与样本数（诊断用）。
    speech_rms_sum: f64,
    speech_weight: u64,
    ready_rms: u32,
    utterances: u64,
}

impl Default for VoiceDetector {
    fn default() -> Self {
        Self {
            noise_floor: 0.0,
            onset_samples: 0,
            silence_samples: 0,
            utterance_samples: 0,
            active: false,
            ready: false,
            trim_front: 0,
            tail_drop: 0,
            speech_rms_sum: 0.0,
            speech_weight: 0,
            ready_rms: 0,
            utterances: 0,
        }
    }
}

impl VoiceDetector {
    /// 处理一帧 PCM（`pcm_len_after` 为写入该帧后的缓冲长度）；返回 `true` 表示这一帧结束了一句语音。
    fn process(&mut self, samples: &[i16], pcm_len_after: usize) -> bool {
        let n = samples.len() as u64;
        if n == 0 {
            return false;
        }
        let rms = frame_rms(samples);
        if self.noise_floor <= 0.0 {
            // 固定低初值：首帧就是说话时也不会把阈值顶到语音之上（噪声底随后在非说话段慢慢上移）。
            self.noise_floor = VOICE_NOISE_FLOOR_MIN;
        }
        let threshold = (self.noise_floor * VOICE_NOISE_RATIO).max(VOICE_MIN_RMS);
        let speech = rms >= threshold;
        if !self.active {
            if !speech {
                // 噪声底只在非说话段慢速自适应：有声音时不追，避免把语音学成噪声。
                self.noise_floor = (self.noise_floor * (1.0 - VOICE_NOISE_ALPHA)
                    + rms * VOICE_NOISE_ALPHA)
                    .max(VOICE_NOISE_FLOOR_MIN);
            }
            if speech {
                self.onset_samples += n;
                self.speech_rms_sum += rms * n as f64;
                self.speech_weight += n;
                if self.onset_samples >= VOICE_ONSET_SAMPLES {
                    self.active = true;
                    self.silence_samples = 0;
                    self.utterance_samples = self.onset_samples;
                    self.onset_samples = 0;
                    self.ready = false;
                    self.trim_front = pcm_len_after
                        .saturating_sub(self.utterance_samples as usize)
                        .saturating_sub(VOICE_PREROLL_SAMPLES);
                }
            } else {
                self.onset_samples = 0;
                self.speech_rms_sum = 0.0;
                self.speech_weight = 0;
            }
            return false;
        }
        self.utterance_samples += n;
        if speech {
            self.silence_samples = 0;
            self.speech_rms_sum += rms * n as f64;
            self.speech_weight += n;
        } else {
            self.silence_samples += n;
        }
        if self.silence_samples >= VOICE_SILENCE_END_SAMPLES
            || self.utterance_samples >= VOICE_MAX_UTTERANCE_SAMPLES
        {
            self.finish_utterance();
            return true;
        }
        false
    }

    /// 结束当前句：标记 ready（等待取走）并记录句尾裁剪量 `tail_drop`。
    fn finish_utterance(&mut self) {
        self.active = false;
        self.tail_drop = self
            .silence_samples
            .saturating_sub(VOICE_TAIL_SAMPLES as u64) as usize;
        self.silence_samples = 0;
        self.ready_rms = if self.speech_weight > 0 {
            (self.speech_rms_sum / self.speech_weight as f64).round() as u32
        } else {
            0
        };
        self.speech_rms_sum = 0.0;
        self.speech_weight = 0;
        self.ready = true;
        self.utterances += 1;
    }

    /// 取走已结束的一句（`ready` 置假）。
    fn take(&mut self) -> Option<VoiceUtterance> {
        if !self.ready {
            return None;
        }
        self.ready = false;
        let samples = self.utterance_samples;
        Some(VoiceUtterance {
            samples,
            duration_ms: samples.saturating_mul(1000) / u64::from(AUDIO_SAMPLE_RATE),
            speech_rms: self.ready_rms,
        })
    }

    /// 缓冲被取走/清空后重置句内状态（保留噪声底）。
    fn reset_utterance(&mut self) {
        self.onset_samples = 0;
        self.silence_samples = 0;
        self.utterance_samples = 0;
        self.active = false;
        self.ready = false;
        self.trim_front = 0;
        self.tail_drop = 0;
        self.speech_rms_sum = 0.0;
        self.speech_weight = 0;
    }
}

/// 句尾裁剪（须在 audio 锁内调用）：丢掉预卷之前的旧音频，缓冲从 [预卷 + 本句] 开始；句尾静音只留
/// [`VOICE_TAIL_SAMPLES`]。静音帧结束（`push_opus_packet`）与无新帧超时结束（`poll_voice_timeout`）两条路径共用。
fn trim_ended_utterance(audio: &mut AudioState) {
    let trim = audio.voice.trim_front.min(audio.pcm.len());
    audio.pcm.drain(..trim);
    audio.voice.trim_front = 0;
    let tail = audio.voice.tail_drop.min(audio.pcm.len());
    let keep = audio.pcm.len() - tail;
    audio.pcm.truncate(keep);
    audio.voice.tail_drop = 0;
}

/// 一帧 PCM 的均方根能量（16-bit 满幅 32768）。
fn frame_rms(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .map(|&sample| {
            let value = f64::from(sample);
            value * value
        })
        .sum();
    (sum / samples.len() as f64).sqrt()
}

struct VideoState {
    h264_packet: H264Packet,
    h264_decoder: Option<H264Decoder>,
    frames: VecDeque<Frame>,
    /// 当前未出帧的 FU-A 分片累计字节数（出帧或超限时清零）。
    fua_pending_bytes: usize,
}

struct AudioState {
    opus_packet: OpusPacket,
    opus_decoder: Option<OpusDecoder>,
    pcm: VecDeque<i16>,
    voice: VoiceDetector,
    /// 最近一个音频帧解码时刻：客户端在句尾停发音频时用超时结束本句。
    last_frame_at: Instant,
}

impl VideoState {
    fn push_frame(&mut self, jpeg: Vec<u8>, ntp_ms: f64, width: u32, height: u32) {
        self.frames.push_back(Frame {
            jpeg: Arc::new(jpeg),
            ntp_ms,
            width,
            height,
        });
        while self.frames.len() > MAX_STORED_FRAMES {
            self.frames.pop_front();
        }
    }
}

/// 媒体帧/音频存储：视频与音频各用独立互斥锁（解码/编码互不阻塞），统计用原子计数；
/// `Arc<MediaStore>` 可跨任务与专用解码线程共享。
pub struct MediaStore {
    video: Mutex<VideoState>,
    audio: Mutex<AudioState>,
    /// 最近一次视频帧解码时刻（`frame_fresh` 判新鲜度用）。
    last_frame_at: Mutex<Option<Instant>>,
    frames_decoded: AtomicU64,
    audio_packets: AtomicU64,
    decode_errors: AtomicU64,
    dropped_packets: AtomicU64,
    /// 一句语音结束时唤醒会话侧 watcher（`notify_one` 在无等待者时存一个许可，不会丢通知）。
    voice_notify: Notify,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// STAP-A（type 24）长度前缀预检：webrtc-rs 的 `H264Packet` 对截断的长度前缀会越界索引，
/// 先在这里挡掉畸形包并按错误计数。
fn valid_stap_a_payload(payload: &[u8]) -> bool {
    if payload.is_empty() || (payload[0] & 0x1F) != STAPA_NALU_TYPE {
        return true;
    }
    let mut offset = 1;
    while offset < payload.len() {
        if offset + 2 > payload.len() {
            return false;
        }
        let size = usize::from(u16::from_be_bytes([payload[offset], payload[offset + 1]]));
        offset += 2;
        if size == 0 || offset + size > payload.len() {
            return false;
        }
        offset += size;
    }
    true
}

fn encode_jpeg(yuv: &DecodedYUV<'_>) -> Option<Vec<u8>> {
    let (width, height) = yuv.dimensions();
    let mut rgb = vec![0u8; yuv.rgb8_len()];
    yuv.write_rgb8(&mut rgb);
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY);
    encoder
        .encode(&rgb, width as u32, height as u32, ExtendedColorType::Rgb8)
        .ok()?;
    Some(jpeg)
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

impl MediaStore {
    /// 创建共享存储并初始化 H.264/Opus 解码器。
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            video: Mutex::new(VideoState {
                h264_packet: H264Packet::default(),
                h264_decoder: H264Decoder::new().ok(),
                frames: VecDeque::with_capacity(MAX_STORED_FRAMES),
                fua_pending_bytes: 0,
            }),
            audio: Mutex::new(AudioState {
                opus_packet: OpusPacket,
                opus_decoder: OpusDecoder::new(AUDIO_SAMPLE_RATE, Channels::Mono).ok(),
                pcm: VecDeque::new(),
                voice: VoiceDetector::default(),
                last_frame_at: Instant::now(),
            }),
            last_frame_at: Mutex::new(None),
            frames_decoded: AtomicU64::new(0),
            audio_packets: AtomicU64::new(0),
            decode_errors: AtomicU64::new(0),
            dropped_packets: AtomicU64::new(0),
            voice_notify: Notify::new(),
        })
    }

    fn note_decode_error(&self) {
        self.decode_errors.fetch_add(1, Ordering::Relaxed);
    }

    /// 处理一个 H.264 RTP 载荷（单 NAL / STAP-A / FU-A）：解包为 Annex-B NAL，
    /// 交给 openh264 解码，成功画面转 RGB 后编码 JPEG 存入环形缓冲（保留最近 64 帧）。
    ///
    /// 任何解包/解码/编码错误只累计 `decode_errors`，不 panic；FU-A 未出帧累计超过
    /// [`MAX_FUA_PENDING_BYTES`] 时重建 `H264Packet` 并计一次错误。若存在未结束的 FU-A
    /// 分片（`fua_pending_bytes > 0`）时收到非 FU-A 包（单 NAL/STAP-A），说明上一串
    /// 分片被丢弃：重建 `H264Packet` 清掉其内部 `fua_buffer` 并计一次错误。
    pub fn push_h264_rtp_payload(&self, payload: &[u8]) {
        if payload.is_empty() {
            return;
        }
        if !valid_stap_a_payload(payload) {
            self.note_decode_error();
            return;
        }
        let is_fua = (payload[0] & 0x1F) == FUA_NALU_TYPE;
        let mut video = lock(&self.video);
        if !is_fua && video.fua_pending_bytes > 0 {
            video.h264_packet = H264Packet::default();
            video.fua_pending_bytes = 0;
            self.note_decode_error();
        }
        let packet = Bytes::copy_from_slice(payload);
        let annexb = match video.h264_packet.depacketize(&packet) {
            Ok(annexb) => annexb,
            Err(_) => {
                self.note_decode_error();
                return;
            }
        };
        if annexb.is_empty() {
            // FU-A 中间分片：尚未收到结束位，累计字节并检查上限。
            video.fua_pending_bytes = video.fua_pending_bytes.saturating_add(payload.len());
            if video.fua_pending_bytes > MAX_FUA_PENDING_BYTES {
                video.h264_packet = H264Packet::default();
                video.fua_pending_bytes = 0;
                self.note_decode_error();
            }
            return;
        }
        video.fua_pending_bytes = 0;
        let Some(decoder) = video.h264_decoder.as_mut() else {
            self.note_decode_error();
            return;
        };
        let mut jpegs: Vec<(Vec<u8>, u32, u32)> = Vec::new();
        let mut decoded = 0u64;
        let mut errors = 0u64;
        for nal in openh264::nal_units(&annexb) {
            match decoder.decode(nal) {
                Ok(Some(yuv)) => {
                    decoded += 1;
                    let (width, height) = yuv.dimensions();
                    match encode_jpeg(&yuv) {
                        Some(jpeg) => jpegs.push((jpeg, width as u32, height as u32)),
                        None => errors += 1,
                    }
                }
                Ok(None) => {}
                Err(_) => errors += 1,
            }
        }
        if decoded > 0 {
            self.frames_decoded.fetch_add(decoded, Ordering::Relaxed);
        }
        if errors > 0 {
            self.decode_errors.fetch_add(errors, Ordering::Relaxed);
        }
        let ntp_ms = now_ms();
        let produced = !jpegs.is_empty();
        for (jpeg, width, height) in jpegs {
            video.push_frame(jpeg, ntp_ms, width, height);
        }
        if produced {
            *lock(&self.last_frame_at) = Some(Instant::now());
        }
    }

    /// 处理一个 Opus RTP 载荷：`OpusPacket` 透传后交给 libopus 解码为单声道 48kHz
    /// PCM，追加到 30 秒缓冲（超限丢最旧），并用 VAD 检测句尾（结束时 `notify_one` 唤醒会话）。
    pub fn push_opus_packet(&self, payload: &[u8]) {
        if payload.is_empty() {
            return;
        }
        let ended = {
            let mut audio = lock(&self.audio);
            let packet = Bytes::copy_from_slice(payload);
            let depacketized = match audio.opus_packet.depacketize(&packet) {
                Ok(data) => data,
                Err(_) => {
                    self.note_decode_error();
                    return;
                }
            };
            let Some(decoder) = audio.opus_decoder.as_mut() else {
                self.note_decode_error();
                return;
            };
            let mut out = vec![0i16; MAX_OPUS_FRAME_SAMPLES];
            match decoder.decode(&depacketized, &mut out, false) {
                Ok(samples) => {
                    let samples = samples.min(out.len());
                    audio.last_frame_at = Instant::now();
                    let overflow = (audio.pcm.len() + samples).saturating_sub(MAX_AUDIO_SAMPLES);
                    for _ in 0..overflow {
                        audio.pcm.pop_front();
                    }
                    audio.voice.trim_front = audio.voice.trim_front.saturating_sub(overflow);
                    audio.pcm.extend(out[..samples].iter().copied());
                    self.audio_packets.fetch_add(1, Ordering::Relaxed);
                    let pcm_len = audio.pcm.len();
                    let ended = audio.voice.process(&out[..samples], pcm_len);
                    if ended {
                        trim_ended_utterance(&mut audio);
                    }
                    ended
                }
                Err(_) => {
                    self.note_decode_error();
                    false
                }
            }
        };
        if ended {
            self.voice_notify.notify_one();
        }
    }

    /// 等待下一句语音结束的通知（[`Self::take_voice_utterance`] 取走结果）。
    pub async fn voice_notified(&self) {
        self.voice_notify.notified().await;
    }

    /// 取走已结束的一句语音（无则 `None`）；PCM 保留到 `take_audio_wav` 取走。
    pub fn take_voice_utterance(&self) -> Option<VoiceUtterance> {
        lock(&self.audio).voice.take()
    }

    /// 客户端在句尾停止发送音频（没有静音帧可数）时，由会话侧定时调用：正在说话且
    /// 超过 [`VOICE_SILENCE_TIMEOUT`] 没收到新音频帧就强制结束本句，并按与静音帧结束相同的规则裁剪 PCM。
    pub fn poll_voice_timeout(&self) {
        let mut audio = lock(&self.audio);
        if audio.voice.active && audio.last_frame_at.elapsed() >= VOICE_SILENCE_TIMEOUT {
            audio.voice.finish_utterance();
            trim_ended_utterance(&mut audio);
        }
    }

    /// 记录一次有界载荷队列满导致的 RTP 载荷丢弃（视频丢帧 / 音频丢包）。
    pub fn record_dropped_packet(&self) {
        self.dropped_packets.fetch_add(1, Ordering::Relaxed);
    }

    /// 队列满丢弃的 RTP 载荷累计数。
    pub fn dropped_packets(&self) -> u64 {
        self.dropped_packets.load(Ordering::Relaxed)
    }

    /// 按时间间隔抽取至多 `max` 帧：最新帧总在末尾；缓冲帧数 ≤ `max` 时全部返回。
    pub fn sample_frames(&self, interval_ms: u64, max: usize) -> Vec<Frame> {
        if max == 0 {
            return Vec::new();
        }
        let video = lock(&self.video);
        if video.frames.len() <= max {
            return video.frames.iter().cloned().collect();
        }
        let interval = interval_ms as f64;
        let mut picked: Vec<Frame> = Vec::with_capacity(max);
        let mut last_selected_ntp: Option<f64> = None;
        for frame in video.frames.iter().rev() {
            let spaced = match last_selected_ntp {
                None => true,
                Some(last) => last - frame.ntp_ms >= interval,
            };
            if spaced {
                last_selected_ntp = Some(frame.ntp_ms);
                picked.push(frame.clone());
                if picked.len() == max {
                    break;
                }
            }
        }
        picked.reverse();
        picked
    }

    /// 最新一帧（无帧时返回 `None`）。
    pub fn latest_frame(&self) -> Option<Frame> {
        lock(&self.video).frames.back().cloned()
    }

    /// 取出并清空 PCM 缓冲并包成 WAV；样本数不足 4,800（100ms）时返回 `None` 且保留缓冲。
    /// 同时重置句内 VAD 状态（保留噪声底）。
    pub fn take_audio_wav(&self) -> Option<Vec<u8>> {
        let mut audio = lock(&self.audio);
        audio.voice.reset_utterance();
        if audio.pcm.len() < MIN_AUDIO_SAMPLES {
            return None;
        }
        let pcm: Vec<i16> = audio.pcm.drain(..).collect();
        Some(wav_from_pcm(&pcm, AUDIO_SAMPLE_RATE))
    }

    /// 清空 PCM 缓冲并重置 VAD（含噪声底；累计句数保留，供会话汇总诊断）。
    pub fn clear_audio(&self) {
        let mut audio = lock(&self.audio);
        audio.pcm.clear();
        let utterances = audio.voice.utterances;
        audio.voice = VoiceDetector::default();
        audio.voice.utterances = utterances;
    }

    /// 当前统计读数。
    pub fn stats(&self) -> MediaStats {
        let frames_stored = lock(&self.video).frames.len() as u64;
        let audio = lock(&self.audio);
        MediaStats {
            frames_decoded: self.frames_decoded.load(Ordering::Relaxed),
            frames_stored,
            audio_samples: audio.pcm.len() as u64,
            audio_packets: self.audio_packets.load(Ordering::Relaxed),
            voice_utterances: audio.voice.utterances,
            decode_errors: self.decode_errors.load(Ordering::Relaxed),
        }
    }

    /// 最近一帧的像素尺寸（宽, 高）；尚无解码帧时返回 `None`。
    pub fn frame_size(&self) -> Option<(u32, u32)> {
        lock(&self.video)
            .frames
            .back()
            .map(|frame| (frame.width, frame.height))
    }

    /// 最近一次视频帧解码距今不超过 `max_age` 时为真（尚无解码帧为假）。
    pub fn frame_fresh(&self, max_age: Duration) -> bool {
        let at = *lock(&self.last_frame_at);
        at.is_some_and(|at| at.elapsed() <= max_age)
    }

    #[cfg(test)]
    fn store_frame_at(&self, jpeg: Vec<u8>, ntp_ms: f64, width: u32, height: u32) {
        lock(&self.video).push_frame(jpeg, ntp_ms, width, height);
        *lock(&self.last_frame_at) = Some(Instant::now());
    }
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;

#[cfg(test)]
mod fua_cap_tests {
    use super::*;

    fn fua_middle(payload_len: usize) -> Vec<u8> {
        // FU-A 类型 28、E=0：`H264Packet::depacketize` 返回空，只累计分片字节。
        let mut packet = vec![0u8; payload_len.max(2)];
        packet[0] = 28;
        packet[1] = 5;
        packet
    }

    #[test]
    fn fua_pending_bytes_are_capped_and_reset() {
        let store = MediaStore::new();
        let packet = fua_middle(1500);
        let needed = MAX_FUA_PENDING_BYTES / packet.len() + 2;
        for _ in 0..needed {
            store.push_h264_rtp_payload(&packet);
        }
        assert_eq!(store.stats().decode_errors, 1);
        assert!(store.latest_frame().is_none());
        // 超限重建后累计清零：少量新分片不会立刻再次计错。
        for _ in 0..10 {
            store.push_h264_rtp_payload(&packet);
        }
        assert_eq!(store.stats().decode_errors, 1);
    }

    #[test]
    fn non_fua_packet_discards_pending_fua_fragments() {
        let store = MediaStore::new();
        let middle = fua_middle(1500);
        // 单 NAL（type 5，IDR）：非 FU-A 包。
        let single = vec![0x65u8, 0x88, 0x84, 0x21];
        // 交替序列：每个 FU-A 中间分片后跟一个单 NAL。若不清理残留分片，
        // H264Packet 内部 fua_buffer 会无限增长；修复后每轮都重建 packetizer 并计错。
        for _ in 0..2000 {
            let before = store.stats().decode_errors;
            store.push_h264_rtp_payload(&middle);
            // 单个 FU-A 中间分片不触发任何错误（仅累计）。
            assert_eq!(store.stats().decode_errors, before);
            store.push_h264_rtp_payload(&single);
            // 非 FU-A 包到达：残留分片被丢弃并计一次错误。
            assert!(store.stats().decode_errors > before);
        }
        // 单 NAL 之后残留已清零：新的 FU-A 分片不会立刻再计错。
        let errors = store.stats().decode_errors;
        store.push_h264_rtp_payload(&middle);
        assert_eq!(store.stats().decode_errors, errors);
    }
}
