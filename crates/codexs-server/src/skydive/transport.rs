//! Skydive WebRTC 传输终结：接受客户端 offer，生成 SDP answer，收集数据通道与媒体轨。
//!
//! API 依据：`docs/evidence/skydive/2026-12-26-233-rust-webrtc-spike.md` §4–§5
//! （webrtc-rs 0.17.5 实测）：默认编解码、允许回环候选、仅 host 候选、手工信令
//! （`gathering_complete_promise`），回调闭包返回 `Pin<Box<dyn Future>>`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{oneshot, watch};
use webrtc::api::APIBuilder;
use webrtc::api::interceptor_registry::register_default_interceptors;
use webrtc::api::media_engine::MediaEngine;
use webrtc::api::setting_engine::SettingEngine;
use webrtc::data_channel::RTCDataChannel;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::interceptor::registry::Registry;
use webrtc::peer_connection::RTCPeerConnection;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::rtp_transceiver::RTCRtpTransceiver;
use webrtc::rtp_transceiver::rtp_codec::RTPCodecType;
use webrtc::rtp_transceiver::rtp_receiver::RTCRtpReceiver;
use webrtc::track::track_remote::TrackRemote;

use crate::skydive::capture::{CaptureClock, CaptureClockBuilder};
use crate::skydive::media::MediaStore;
use crate::skydive::session::log_skydive_event;
use crate::state::LogSink;

/// 201 响应里 SDP answer 的最大字节数（规格 §2.5）。
pub const MAX_ANSWER_BYTES: usize = 1024 * 1024;
/// ICE 收集完成等待上限。
const GATHER_TIMEOUT: Duration = Duration::from_secs(10);
/// 视频/音频 RTP 载荷有界队列容量（满时丢弃并计数）。
const VIDEO_PAYLOAD_CAP: usize = 256;
const AUDIO_PAYLOAD_CAP: usize = 1024;
/// 入站数据通道消息上限（256 KiB）：超 65,536 字节的事件仍能到达
/// `parse_client_event` → `TooLarge` 记日志后忽略，而不是被 SCTP 层关闭通道。
const SCTP_MAX_MESSAGE_SIZE_CAN_RECEIVE: u32 = 256 * 1024;
/// 每个视频轨最多记录几条 RTP 头诊断摘要（随会话汇总日志输出）。
const RTP_PROBE_LIMIT: usize = 4;
/// NTP 纪元（1900-01-01）到 Unix 纪元（1970-01-01）的毫秒差。
const NTP_UNIX_EPOCH_OFFSET_MS: i64 = 2_208_988_800_000;

/// 当前时刻的 NTP 毫秒（与客户端抓拍时间戳同口径）。
fn ntp_ms_now() -> i64 {
    let unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    unix_ms + NTP_UNIX_EPOCH_OFFSET_MS
}

fn format_extensions(extensions: &[webrtc::rtp::header::Extension]) -> String {
    extensions
        .iter()
        .map(|ext| {
            let hex: String = ext.payload.iter().map(|b| format!("{b:02x}")).collect();
            format!("{}={hex}", ext.id)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 已接受的 offer：PeerConnection、answer SDP、数据通道/打开/关闭信号与媒体存储。
pub struct AcceptedOffer {
    pub pc: Arc<RTCPeerConnection>,
    pub answer_sdp: String,
    /// 服务端按客户端同一参数创建的 negotiated 数据通道（label `""`、id 0、有序可靠）。
    pub dc: Arc<RTCDataChannel>,
    pub open_rx: oneshot::Receiver<()>,
    pub media: Arc<MediaStore>,
    /// 抓拍时钟：RTCP Sender Report 映射 + 最新视频帧时间戳（`input_video_capture_ntp_ms` 的来源）。
    pub clock: Arc<CaptureClock>,
    pub closed_rx: watch::Receiver<bool>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Audio 轨选择结果（见 [`select_audio_track`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTrackDecision {
    /// 主音频轨：接收并挂解码线程。
    Accept,
    /// 系统回放音（track id 含 `system`，如 `system-audio`）：忽略。
    IgnoreSystem,
    /// 已接收过主音频轨后的其它未知音频轨：忽略。
    IgnoreSecondary,
}

/// 纯函数：决定是否接收一条 Audio 轨（只接收主音频轨，避免系统回放音混入 VAD/ASR）。
///
/// - track id 为 `audio`：主音频轨，接收；
/// - track id 含 `system`（大小写不敏感，如 `system-audio`）：系统回放音，忽略；
/// - 其它未知 id：仅在尚未接收过主音频轨时作为首条接收（兼容真机），之后忽略。
pub fn select_audio_track(track_id: &str, primary_accepted: bool) -> AudioTrackDecision {
    if track_id == "audio" {
        return AudioTrackDecision::Accept;
    }
    if track_id.to_ascii_lowercase().contains("system") {
        return AudioTrackDecision::IgnoreSystem;
    }
    if primary_accepted {
        AudioTrackDecision::IgnoreSecondary
    } else {
        AudioTrackDecision::Accept
    }
}

/// 诊断日志里的轨 id 摘要（截断到 64 字符，避免把原始长字段整段写进日志）。
fn clip_track_id(track_id: &str) -> String {
    track_id.chars().take(64).collect()
}

/// 原子判定并占用主音频轨名额：未知 id 用 CAS 保证并发下只有首条被接收。
fn claim_audio_track(track_id: &str, audio_selected: &AtomicBool) -> AudioTrackDecision {
    let primary_accepted = audio_selected.load(Ordering::Acquire);
    let decision = select_audio_track(track_id, primary_accepted);
    if decision != AudioTrackDecision::Accept {
        return decision;
    }
    if track_id == "audio" {
        audio_selected.store(true, Ordering::Release);
        return AudioTrackDecision::Accept;
    }
    if audio_selected
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        AudioTrackDecision::Accept
    } else {
        AudioTrackDecision::IgnoreSecondary
    }
}

async fn close_on_error(
    pc: &Arc<RTCPeerConnection>,
    message: String,
) -> Result<AcceptedOffer, String> {
    let _ = pc.close().await;
    Err(message)
}

/// 接受客户端 offer SDP，生成 answer 并收集 host 候选。
///
/// 客户端用 `negotiated=true`、id 0、label `""` 预建数据通道（不做 DCEP 协商），
/// 所以服务端必须用相同参数自建通道配对（逆向补证 `2026-12-26-233-implementation-details.md` §3）；
/// 该通道在 `create_answer` 之前创建，answer 才会带 `m=application` 并绑定 SCTP 流 0。
/// `on_open` 发 `open_rx`；`on_track` 按轨类型把 RTP 载荷交给 [`MediaStore`]；
/// PeerConnection 进入 Failed/Closed/Disconnected 时 `closed_rx` 变为 `true`。
pub async fn accept_offer(
    offer_sdp: String,
    log: Option<Arc<LogSink>>,
) -> Result<AcceptedOffer, String> {
    let mut media_engine = MediaEngine::default();
    media_engine
        .register_default_codecs()
        .map_err(|error| format!("注册默认编解码器失败：{error}"))?;
    let mut setting_engine = SettingEngine::default();
    setting_engine.set_include_loopback_candidate(true);
    setting_engine.set_sctp_max_message_size_can_receive(SCTP_MAX_MESSAGE_SIZE_CAN_RECEIVE);
    let mut registry = Registry::new();
    registry = register_default_interceptors(registry, &mut media_engine)
        .map_err(|error| format!("注册默认拦截器失败：{error}"))?;
    // 抓拍时钟拦截器挂在默认拦截器之后：只读入站 RTCP Sender Report，不改包。
    let clock = Arc::new(CaptureClock::new());
    registry.add(Box::new(CaptureClockBuilder::new(clock.clone())));
    let api = APIBuilder::new()
        .with_media_engine(media_engine)
        .with_setting_engine(setting_engine)
        .with_interceptor_registry(registry)
        .build();
    let config = RTCConfiguration {
        ice_servers: vec![],
        ..Default::default()
    };
    let pc = Arc::new(
        api.new_peer_connection(config)
            .await
            .map_err(|error| format!("创建 PeerConnection 失败：{error}"))?,
    );

    let media = MediaStore::new();
    let (closed_tx, closed_rx) = watch::channel(false);

    let media_for_track = media.clone();
    let clock_for_track = clock.clone();
    let audio_selected = Arc::new(AtomicBool::new(false));
    let audio_for_track = audio_selected.clone();
    let log_for_track = log.clone();
    pc.on_track(Box::new(
        move |track: Arc<TrackRemote>,
              receiver: Arc<RTCRtpReceiver>,
              _transceiver: Arc<RTCRtpTransceiver>| {
            let media = media_for_track.clone();
            let clock = clock_for_track.clone();
            let audio_selected = audio_for_track.clone();
            let log = log_for_track.clone();
            Box::pin(async move {
                let kind = track.kind();
                let cap = match kind {
                    RTPCodecType::Video => {
                        // 只接受视频轨 SSRC 的 Sender Report（音频轨 48 kHz 时钟不能用于视频换算）。
                        clock.set_video_ssrc(track.ssrc());
                        VIDEO_PAYLOAD_CAP
                    }
                    RTPCodecType::Audio => {
                        let track_id = track.id();
                        match claim_audio_track(&track_id, &audio_selected) {
                            AudioTrackDecision::Accept => AUDIO_PAYLOAD_CAP,
                            decision => {
                                let reason = match decision {
                                    AudioTrackDecision::IgnoreSystem => "system",
                                    _ => "secondary",
                                };
                                log_skydive_event(
                                    log.as_deref(),
                                    "skydive_v1_event",
                                    format!(
                                        "audio_track_ignored id={} reason={reason}",
                                        clip_track_id(&track_id)
                                    ),
                                );
                                return;
                            }
                        }
                    }
                    _ => return,
                };
                // webrtc-rs 不会自动消费接收端 RTCP：必须自己读，拦截器链（抓拍时钟读 Sender Report）才会被驱动。
                tokio::spawn(async move {
                    while let Ok((packets, _)) = receiver.read_rtcp().await {
                        if packets.is_empty() {
                            break;
                        }
                    }
                });
                // 解码/编码移出 tokio worker：专用 std::thread + 有界队列；
                // async 读循环只做 try_send，队列满则丢弃并计数，读循环结束 drop 发送端退出线程。
                let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(cap);
                let worker_media = media.clone();
                let _worker = std::thread::spawn(move || {
                    while let Ok(payload) = rx.recv() {
                        match kind {
                            RTPCodecType::Video => worker_media.push_h264_rtp_payload(&payload),
                            RTPCodecType::Audio => worker_media.push_opus_packet(&payload),
                            _ => {}
                        }
                    }
                });
                tokio::spawn(async move {
                    let mut probed = 0usize;
                    while let Ok((packet, _attributes)) = track.read_rtp().await {
                        if kind == RTPCodecType::Video {
                            clock.on_video_rtp(packet.header.timestamp);
                            if probed < RTP_PROBE_LIMIT {
                                probed += 1;
                                clock.note_probe(format!(
                                    "ts={} arr_ntp_ms={} ext_profile={} ext=[{}]",
                                    packet.header.timestamp,
                                    ntp_ms_now(),
                                    packet.header.extension_profile,
                                    format_extensions(&packet.header.extensions),
                                ));
                            }
                        }
                        if tx.try_send(packet.payload.to_vec()).is_err() {
                            media.record_dropped_packet();
                        }
                    }
                });
            })
        },
    ));

    let state_tx = closed_tx.clone();
    pc.on_peer_connection_state_change(Box::new(move |state: RTCPeerConnectionState| {
        let state_tx = state_tx.clone();
        Box::pin(async move {
            if matches!(
                state,
                RTCPeerConnectionState::Failed
                    | RTCPeerConnectionState::Closed
                    | RTCPeerConnectionState::Disconnected
            ) {
                let _ = state_tx.send(true);
            }
        })
    }));

    let offer = match RTCSessionDescription::offer(offer_sdp) {
        Ok(offer) => offer,
        Err(error) => return close_on_error(&pc, format!("offer SDP 非法：{error}")).await,
    };
    if let Err(error) = pc.set_remote_description(offer).await {
        return close_on_error(&pc, format!("set_remote_description 失败：{error}")).await;
    }
    let dc_init = RTCDataChannelInit {
        ordered: Some(true),
        negotiated: Some(0),
        ..Default::default()
    };
    let dc = match pc.create_data_channel("", Some(dc_init)).await {
        Ok(dc) => dc,
        Err(error) => return close_on_error(&pc, format!("创建数据通道失败：{error}")).await,
    };
    let (open_tx, open_rx) = oneshot::channel();
    let open_tx = Arc::new(Mutex::new(Some(open_tx)));
    dc.on_open(Box::new(move || {
        if let Some(tx) = lock(&open_tx).take() {
            let _ = tx.send(());
        }
        Box::pin(async {})
    }));
    let answer = match pc.create_answer(None).await {
        Ok(answer) => answer,
        Err(error) => return close_on_error(&pc, format!("create_answer 失败：{error}")).await,
    };
    let mut gathering = pc.gathering_complete_promise().await;
    if let Err(error) = pc.set_local_description(answer).await {
        return close_on_error(&pc, format!("set_local_description 失败：{error}")).await;
    }
    let _ = tokio::time::timeout(GATHER_TIMEOUT, gathering.recv()).await;
    let answer_sdp = match pc.local_description().await {
        Some(description) => description.sdp,
        None => return close_on_error(&pc, "local_description 为空".to_string()).await,
    };
    if answer_sdp.len() > MAX_ANSWER_BYTES {
        return close_on_error(&pc, format!("answer SDP 超过 {MAX_ANSWER_BYTES} 字节")).await;
    }

    Ok(AcceptedOffer {
        pc,
        answer_sdp,
        dc,
        open_rx,
        media,
        clock,
        closed_rx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_track_selection_prefers_primary_audio_and_ignores_system() {
        assert_eq!(
            select_audio_track("audio", false),
            AudioTrackDecision::Accept
        );
        assert_eq!(
            select_audio_track("audio", true),
            AudioTrackDecision::Accept
        );
        assert_eq!(
            select_audio_track("system-audio", false),
            AudioTrackDecision::IgnoreSystem
        );
        assert_eq!(
            select_audio_track("System-Audio", true),
            AudioTrackDecision::IgnoreSystem
        );
    }

    #[test]
    fn audio_track_selection_accepts_first_unknown_then_ignores_later() {
        assert_eq!(
            select_audio_track("mic-1", false),
            AudioTrackDecision::Accept
        );
        assert_eq!(
            select_audio_track("mic-1", true),
            AudioTrackDecision::IgnoreSecondary
        );
        assert_eq!(
            select_audio_track("", true),
            AudioTrackDecision::IgnoreSecondary
        );
    }

    #[test]
    fn claim_audio_track_accepts_only_one_unknown_track_under_race() {
        let selected = Arc::new(AtomicBool::new(false));
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|index| {
                let selected = selected.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    claim_audio_track(&format!("mic-{index}"), &selected)
                })
            })
            .collect();
        let decisions: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(
            decisions
                .iter()
                .filter(|decision| **decision == AudioTrackDecision::Accept)
                .count(),
            1
        );
        assert_eq!(
            decisions
                .iter()
                .filter(|decision| **decision == AudioTrackDecision::IgnoreSecondary)
                .count(),
            1
        );
        assert_eq!(
            claim_audio_track("mic-9", &selected),
            AudioTrackDecision::IgnoreSecondary
        );
    }
}
