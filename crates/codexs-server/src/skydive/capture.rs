//! 抓拍时钟：从入站 RTCP Sender Report 建立「视频 RTP 时间戳 → 抓拍 NTP 毫秒」映射，
//! 并记录最新视频帧的 RTP 时间戳，为 `computer.commands` 的 `input_video_capture_ntp_ms`
//! 提供客户端抓拍图片 ID（Skydive 客户端 `SkydiveAppSession.Picture` 以抓拍 NTP 毫秒标识每帧）。
//!
//! 背景（2026-12-28 实测与逆向）：`computer.commands` 的 Update 带 `input_video_capture_ntp_ms`；
//! 客户端在 `sub_1404EEBE0` 里按它到抓拍队列中做精确匹配，匹配不到（含传 0/nil）就回
//! `skipped [stale_context]` 并跳过命令。映射来自客户端发出的 RTCP Sender Report
//! （`ntp_time` 32.32 定点 + 对应 `rtp_time`，90 kHz）。

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use webrtc::interceptor::stream_info::StreamInfo;
use webrtc::interceptor::{
    Attributes, Interceptor, InterceptorBuilder, RTCPReader, RTCPWriter, RTPReader, RTPWriter,
};
use webrtc::rtcp::packet::Packet as RtcpPacket;
use webrtc::rtcp::sender_report::SenderReport;

/// 视频 RTP 时钟频率（H.264/90000）。
pub const RTP_CLOCK_HZ: i64 = 90_000;
/// 诊断摘要最多保留条数。
const PROBE_LIMIT: usize = 4;

type InterceptorResult<T> = std::result::Result<T, webrtc::interceptor::Error>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SenderClock {
    ssrc: u32,
    /// 截断到整毫秒的 SR NTP 时间（仅 `sender_clock()` 与测试用；换算一律用 `ntp_raw`）。
    ntp_ms: i64,
    rtp_ts: u32,
    /// 原始 SR 字段（32.32 定点 NTP 秒），精确换算与日志核对用。
    ntp_raw: u64,
}

#[derive(Debug, Default)]
struct State {
    sr: Option<SenderClock>,
    latest_video_rtp: Option<u32>,
}

/// 会话内共享的抓拍时钟：拦截器写 Sender Report，视频读循环写最新 RTP 时间戳，命令下发前读换算结果。
#[derive(Debug, Default)]
pub struct CaptureClock {
    state: Mutex<State>,
    /// 视频轨 SSRC（`set_video_ssrc` 设置；0 表示未知）。只接受该 SSRC 的 Sender Report，
    /// 避免音频轨（48 kHz 时钟）的 SR 覆盖视频（90 kHz）映射。
    video_ssrc: AtomicU32,
    video_frames: AtomicU64,
    sender_reports: AtomicU64,
    /// 诊断：前几条视频 RTP 包摘要（RTP 时间戳、到达时刻、头扩展），随会话汇总日志输出。
    probe: Mutex<Vec<String>>,
    /// 诊断：入站 RTCP 读取次数、包数与前几条包摘要（确认客户端是否发 Sender Report）。
    rtcp_reads: AtomicU64,
    rtcp_packets: AtomicU64,
    rtcp_probe: Mutex<Vec<String>>,
}

fn map_rtp_to_ntp_ms(sr: &SenderClock, rtp_ts: u32) -> i64 {
    let delta = (rtp_ts.wrapping_sub(sr.rtp_ts) as i32) as i64;
    // 精确换算：SR 的 ntp_time 是 32.32 定点秒，与 RTP 增量相加后四舍五入到毫秒，作为候选基准 base。
    // 口径依据（2026-12-28 真机会话，`logs/server.jsonl`）：客户端抓拍队列的 Picture ID ∈ {base, base+1}，
    // 相位逐会话漂移（SR 小数 0.17/0.25/0.61/0.92 两态混现；0.37 以 base+1 为主；0.68/0.80 以 base 为主；base+2 从未命中）。
    // 因此命令不能只发一个候选：统一发 `[base, base+1]` 候选对（相邻 Picture 间隔 16–17ms，至多命中一条）。
    let denom = (1i128 << 32) * RTP_CLOCK_HZ as i128;
    let total =
        (sr.ntp_raw as i128) * 1000 * RTP_CLOCK_HZ as i128 + (delta as i128) * 1000 * (1i128 << 32);
    (total + denom / 2).div_euclid(denom) as i64
}

impl CaptureClock {
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置视频轨 SSRC：此后只接受该 SSRC 的 Sender Report（其它轨时钟不同，不能用于视频换算）。
    pub fn set_video_ssrc(&self, ssrc: u32) {
        self.video_ssrc.store(ssrc, Ordering::Relaxed);
    }

    /// 收到 RTCP Sender Report：`ntp_time` 为 32.32 定点 NTP 秒（自 1900-01-01），
    /// `rtp_time` 为同一时刻的 RTP 时间戳（90 kHz）。已知视频 SSRC 时忽略其它 SSRC（如音频轨 48 kHz）。
    pub fn on_sender_report(&self, ssrc: u32, ntp_time: u64, rtp_time: u32) {
        let video_ssrc = self.video_ssrc.load(Ordering::Relaxed);
        if video_ssrc != 0 && ssrc != video_ssrc {
            return;
        }
        let secs = (ntp_time >> 32) as i64;
        let frac = (ntp_time & 0xFFFF_FFFF) as i64;
        let ntp_ms = secs * 1000 + ((frac * 1000) >> 32);
        lock(&self.state).sr = Some(SenderClock {
            ssrc,
            ntp_ms,
            rtp_ts: rtp_time,
            ntp_raw: ntp_time,
        });
        self.sender_reports.fetch_add(1, Ordering::Relaxed);
    }

    /// 收到一个视频 RTP 包：记录其时间戳（同一帧的多个分片时间戳相同）。
    pub fn on_video_rtp(&self, rtp_ts: u32) {
        let mut state = lock(&self.state);
        if state.latest_video_rtp != Some(rtp_ts) {
            state.latest_video_rtp = Some(rtp_ts);
            self.video_frames.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// 把视频 RTP 时间戳换算为抓拍时刻的 NTP 毫秒（四舍五入到毫秒 = 候选基准 base）；客户端 Picture ID 为 base 或 base+1，
    /// 命令用 `[base, base+1]` 候选对覆盖。尚无 Sender Report 时返回 `None`。
    pub fn capture_ntp_ms(&self, rtp_ts: u32) -> Option<i64> {
        let sr = lock(&self.state).sr?;
        Some(map_rtp_to_ntp_ms(&sr, rtp_ts))
    }

    /// 最新视频帧的抓拍 NTP 毫秒；尚无 Sender Report 或尚无视频帧时返回 `None`。
    pub fn latest_capture_ntp_ms(&self) -> Option<i64> {
        let state = lock(&self.state);
        let sr = state.sr?;
        let rtp_ts = state.latest_video_rtp?;
        Some(map_rtp_to_ntp_ms(&sr, rtp_ts))
    }

    /// 已收到的视频帧数（按 RTP 时间戳变化计）。
    pub fn video_frames(&self) -> u64 {
        self.video_frames.load(Ordering::Relaxed)
    }

    /// 已收到的 RTCP Sender Report 条数。
    pub fn sender_reports(&self) -> u64 {
        self.sender_reports.load(Ordering::Relaxed)
    }

    /// 最近一次（视频 SSRC）Sender Report 的 (ssrc, ntp_ms, rtp_ts)，仅测试使用。
    pub fn sender_clock(&self) -> Option<(u32, i64, u32)> {
        lock(&self.state)
            .sr
            .map(|sr| (sr.ssrc, sr.ntp_ms, sr.rtp_ts))
    }

    /// 记录一条视频 RTP 包诊断摘要（最多保留前 [`PROBE_LIMIT`] 条）。
    pub fn note_probe(&self, line: String) {
        let mut probe = lock(&self.probe);
        if probe.len() < PROBE_LIMIT {
            probe.push(line);
        }
    }

    /// 已记录的视频 RTP 包诊断摘要。
    pub fn probe_lines(&self) -> Vec<String> {
        lock(&self.probe).clone()
    }

    /// 诊断：记录一批入站 RTCP 包（计数 + 前几条摘要）。
    pub fn note_rtcp_batch(&self, packets: &[Box<dyn RtcpPacket + Send + Sync>]) {
        self.rtcp_reads.fetch_add(1, Ordering::Relaxed);
        self.rtcp_packets
            .fetch_add(packets.len() as u64, Ordering::Relaxed);
        let mut probe = lock(&self.rtcp_probe);
        for packet in packets {
            if probe.len() >= PROBE_LIMIT {
                break;
            }
            let text: String = format!("{packet}").chars().take(120).collect();
            probe.push(text);
        }
    }

    /// 诊断：(入站 RTCP 读取次数, 包数, 前几条包摘要)。
    pub fn rtcp_probe(&self) -> (u64, u64, Vec<String>) {
        (
            self.rtcp_reads.load(Ordering::Relaxed),
            self.rtcp_packets.load(Ordering::Relaxed),
            lock(&self.rtcp_probe).clone(),
        )
    }

    /// 诊断：(SR 原始 ntp_time, SR rtp_time, 最新视频 RTP 时间戳)。
    pub fn raw_probe(&self) -> Option<(u64, u32, u32)> {
        let state = lock(&self.state);
        let sr = state.sr?;
        let latest = state.latest_video_rtp?;
        Some((sr.ntp_raw, sr.rtp_ts, latest))
    }
}

/// 把抓拍时钟挂进 webrtc-rs 拦截器链：读入站 RTCP，遇到 Sender Report 就更新映射。
pub struct CaptureClockBuilder {
    clock: Arc<CaptureClock>,
}

impl CaptureClockBuilder {
    pub fn new(clock: Arc<CaptureClock>) -> Self {
        Self { clock }
    }
}

impl InterceptorBuilder for CaptureClockBuilder {
    fn build(&self, _id: &str) -> InterceptorResult<Arc<dyn Interceptor + Send + Sync>> {
        Ok(Arc::new(CaptureClockInterceptor {
            clock: self.clock.clone(),
        }))
    }
}

struct CaptureClockInterceptor {
    clock: Arc<CaptureClock>,
}

struct CaptureClockRtcpReader {
    parent: Arc<dyn RTCPReader + Send + Sync>,
    clock: Arc<CaptureClock>,
}

#[async_trait]
impl RTCPReader for CaptureClockRtcpReader {
    async fn read(
        &self,
        buf: &mut [u8],
        attributes: &Attributes,
    ) -> InterceptorResult<(Vec<Box<dyn RtcpPacket + Send + Sync>>, Attributes)> {
        let (packets, attr) = self.parent.read(buf, attributes).await?;
        self.clock.note_rtcp_batch(&packets);
        for packet in &packets {
            if let Some(sr) = packet.as_any().downcast_ref::<SenderReport>() {
                self.clock
                    .on_sender_report(sr.ssrc, sr.ntp_time, sr.rtp_time);
            }
        }
        Ok((packets, attr))
    }
}

#[async_trait]
impl Interceptor for CaptureClockInterceptor {
    async fn bind_rtcp_reader(
        &self,
        reader: Arc<dyn RTCPReader + Send + Sync>,
    ) -> Arc<dyn RTCPReader + Send + Sync> {
        Arc::new(CaptureClockRtcpReader {
            parent: reader,
            clock: self.clock.clone(),
        })
    }

    async fn bind_rtcp_writer(
        &self,
        writer: Arc<dyn RTCPWriter + Send + Sync>,
    ) -> Arc<dyn RTCPWriter + Send + Sync> {
        writer
    }

    async fn bind_local_stream(
        &self,
        _info: &StreamInfo,
        writer: Arc<dyn RTPWriter + Send + Sync>,
    ) -> Arc<dyn RTPWriter + Send + Sync> {
        writer
    }

    async fn unbind_local_stream(&self, _info: &StreamInfo) {}

    async fn bind_remote_stream(
        &self,
        _info: &StreamInfo,
        reader: Arc<dyn RTPReader + Send + Sync>,
    ) -> Arc<dyn RTPReader + Send + Sync> {
        reader
    }

    async fn unbind_remote_stream(&self, _info: &StreamInfo) {}

    async fn close(&self) -> InterceptorResult<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
