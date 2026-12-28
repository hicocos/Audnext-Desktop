//! Crop and re-encode locally. Keep at most one preview for this signed-in
//! account. There is no filesystem path, EXIF data or original upload here.
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::verification::{CAPTCHA, Proof};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};
use std::{
    ffi::{CStr, CString},
    io::Cursor,
    sync::atomic::{AtomicBool, Ordering},
};
const INVALID: &str = "请选用可读取的 JPEG、PNG 或 WebP 图片，最大 16 MB";
const STALE: &str = "头像状态已变化，请重新打开账号中心";
pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;

// A late startup read must never overwrite an account refresh or draft.
struct Badge {
    name: String,
    id: Option<Uuid>,
    image: Option<Vec<u8>>,
}
#[derive(Default)]
pub(super) struct Identity {
    task: Option<tokio::task::JoinHandle<Result<Badge>>>,
    name: Option<CString>,
    cancelled: Arc<AtomicBool>,
}

impl Identity {
    pub(super) fn set_name(&mut self, name: &str) -> Result<()> {
        self.name = Some(CString::new(name).map_err(|_| INVALID_PAGE)?);
        self.cancelled.store(true, Ordering::Release);
        Ok(())
    }

    pub(super) fn close(&mut self, rt: &Runtime) {
        self.name = None;
        self.cancelled.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            // Drain the worker before the account is unwrapped for logout.
            // A single-use cookie exchange must not be cancelled halfway.
            let _ = rt.block_on(task);
        }
    }
}

// Retry brief transport failures once. A missing or forbidden photo is
// final, and can never hide the signed-in username.
async fn read_badge<T, F: Future<Output = Result<T>>>(request: impl Fn() -> F) -> Result<T> {
    match request().await {
        Err(error) if audnext_site::media::retryable(error) => {
            tokio::time::sleep(Duration::from_millis(200)).await;
            request().await
        }
        result => result,
    }
}

impl Reader {
    pub fn poll_identity(&mut self) -> Result<Option<&CStr>> {
        self.discard_expired();
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        if self.identity.name.is_none() {
            if let Some(task) = self.identity.task.as_ref() {
                if !task.is_finished() {
                    return Ok(None);
                }
                let task = self.identity.task.take().ok_or(SIGN_IN)?;
                let badge = self.rt.block_on(task).map_err(|_| INVALID_PAGE)??;
                self.identity.set_name(&badge.name)?;
                self.avatar.id = badge.id;
                self.avatar.current = badge.image;
            } else {
                let account = session.clone();
                let cancelled = Arc::new(AtomicBool::new(false));
                self.identity.cancelled = cancelled.clone();
                self.identity.task = Some(self.rt.spawn(async move {
                    let check = || {
                        if cancelled.load(Ordering::Acquire) {
                            Err(STALE)
                        } else {
                            Ok(())
                        }
                    };
                    let media = MediaReader::interruptible(&account, &check);
                    let info = read_badge(|| media.identity()).await?;
                    let image = if let Some(id) = info.avatar_id
                        && let Ok(data) = read_badge(|| media.avatar(id)).await
                    {
                        tokio::task::spawn_blocking(move || album::png(data, 256))
                            .await
                            .ok()
                            .and_then(Result::ok)
                    } else {
                        None
                    };
                    Ok(Badge {
                        name: info.username,
                        id: info.avatar_id,
                        image,
                    })
                }));
                return Ok(None);
            }
        }
        Ok(self.identity.name.as_deref())
    }
    pub fn account_picture(&self) -> Option<Vec<u8>> {
        if !self.active() || self.offline {
            return None;
        }
        self.avatar.current.clone()
    }
}

#[derive(Default)]
pub(super) struct Avatar {
    token: Uuid,
    id: Option<Uuid>,
    current: Option<Vec<u8>>,
    draft: Option<Crop>,
}
struct Crop {
    source: DynamicImage,
    x: i64,
    y: i64,
    zoom: u32,
    jpeg: Vec<u8>,
}
impl Crop {
    fn new(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(INVALID);
        }
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| INVALID)?;
        if !matches!(
            reader.format(),
            Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
        ) {
            return Err(INVALID);
        }
        let mut budget = Limits::default();
        budget.max_image_width = Some(8192);
        budget.max_image_height = Some(8192);
        budget.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(budget);
        let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
        if decoder.total_bytes() > 128 * 1024 * 1024 {
            return Err(INVALID);
        }
        let orientation = decoder.orientation().map_err(|_| INVALID)?;
        let mut source = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
        source.apply_orientation(orientation);
        if source.width().max(source.height()) > 1600 {
            source = source.resize(1600, 1600, FilterType::Triangle);
        }
        let mut crop = Self {
            source,
            x: 0,
            y: 0,
            zoom: 100,
            jpeg: Vec::new(),
        };
        crop.tune(0)?;
        Ok(crop)
    }

    fn side(&self) -> i64 {
        i64::from((self.source.width().min(self.source.height()) * 100 / self.zoom).max(1))
    }
    fn tune(&mut self, step: i64) -> Result<()> {
        let distance = (self.side() / 10).max(1);
        match step {
            0 | 4 => {
                if step == 4 {
                    self.source = self.source.rotate90();
                }
                self.zoom = 100;
                self.x = i64::from(self.source.width() / 2);
                self.y = i64::from(self.source.height() / 2);
            }
            1 => self.zoom = (self.zoom + 25).min(400),
            -1 => self.zoom = (self.zoom - 25).max(100),
            -2 => self.x -= distance,
            2 => self.x += distance,
            -3 => self.y -= distance,
            3 => self.y += distance,
            _ => return Err(INVALID_PAGE),
        }
        let n = self.side();
        let x = (self.x - n / 2).clamp(0, i64::from(self.source.width()) - n);
        let y = (self.y - n / 2).clamp(0, i64::from(self.source.height()) - n);
        self.x = x + n / 2;
        self.y = y + n / 2;
        let frame = self
            .source
            .crop_imm(x as u32, y as u32, n as u32, n as u32)
            .resize_exact(256, 256, FilterType::Lanczos3)
            .to_rgba8();
        let rgb = image::RgbImage::from_fn(256, 256, |x, y| {
            let [r, g, b, a] = frame.get_pixel(x, y).0;
            image::Rgb([r, g, b].map(|v| {
                let a = u32::from(a);
                ((u32::from(v) * a + 255 * (255 - a) + 127) / 255) as u8
            }))
        });
        let mut data = vec![];
        JpegEncoder::new_with_quality(&mut data, 92)
            .encode_image(&rgb)
            .map_err(|_| INVALID)?;
        if data.len() > 128 * 1024 {
            return Err(INVALID);
        }
        self.jpeg = data;
        Ok(())
    }
}

impl Reader {
    pub(super) fn avatar_commands(&mut self, id: Option<Uuid>) -> Result<Vec<Cmd>> {
        if id != self.avatar.id {
            self.avatar.current = None;
        }
        self.avatar.id = id;
        self.avatar.token = Uuid::new_v4();
        self.avatar.draft = None;
        if let Some(id) = id
            && self.avatar.current.is_none()
        {
            let data = self.online(async |s| s.avatar(id).await);
            if !self.active() {
                return Err(SIGN_IN);
            }
            // A missing image shouldn't block profile or device management.
            self.avatar.current = data.and_then(|bytes| album::png(bytes, 256)).ok();
        }
        let mut cmds = vec![
            Cmd::new(
                if id.is_some() {
                    "更换头像"
                } else {
                    "上传头像"
                },
                "avatar.choose",
            )
            .key(self.avatar.token),
        ];
        if id.is_some() {
            cmds.push(
                Cmd::new("恢复默认头像", "avatar.remove")
                    .key(self.avatar.token)
                    .confirm("移除此站点账号的自定义头像？其他设备也会恢复默认头像。"),
            );
        }
        Ok(cmds)
    }
    pub fn avatar_image(&self) -> Option<Vec<u8>> {
        if !self.active() {
            return None;
        }
        self.avatar
            .draft
            .as_ref()
            .map(|d| d.jpeg.clone())
            .or_else(|| self.avatar.current.clone())
    }
    fn check_avatar(&self, key: &str) -> Result<()> {
        if self.avatar.token.is_nil() || self.avatar.token.to_string() != key {
            return Err(STALE);
        }
        Ok(())
    }
    pub fn avatar_prepare(&mut self, key: &str, bytes: &[u8]) -> Result<String> {
        self.discard_expired();
        self.check_avatar(key)?;
        self.avatar.draft = Some(Crop::new(bytes)?);
        self.avatar.token = Uuid::new_v4();
        let panel = self.crop_panel()?;
        serde_json::to_string(&panel).map_err(|_| INVALID)
    }
    fn crop_panel(&self) -> Result<Panel> {
        let draft = self.avatar.draft.as_ref().ok_or(STALE)?;
        let token = self.avatar.token;
        let mut actions = vec![];
        for (title, step) in [
            ("缩小", -1),
            ("放大", 1),
            ("向左", -2),
            ("向右", 2),
            ("向上", -3),
            ("向下", 3),
            ("旋转", 4),
            ("居中", 0),
        ] {
            actions.push(Cmd::new(title, "avatar.crop").key(token).arg(step));
        }
        Ok(Panel {
            title: "裁剪头像".into(),
            note: "调整取景范围。上传时仅发送下方预览中的 JPEG，不上传原图。".into(),
            flags: 22,
            rows: vec![Entry {
                title: format!(
                    "{}%  ·  256 × 256  ·  {} KiB",
                    draft.zoom,
                    draft.jpeg.len().div_ceil(1024)
                ),
                actions,
                ..Default::default()
            }],
            actions: vec![
                Cmd::new("确认并上传头像", "avatar.save").key(token),
                Cmd::new("重新选择", "avatar.choose").key(token),
                Cmd::new("取消", "account"),
            ],
            ..Default::default()
        })
    }

    pub(super) fn verify_action(&mut self, scene: &str, action: Cmd) -> Result<Panel> {
        let config = self.online(async |s| s.widget(scene).await)?;
        let html = signin::widget(config)?
            .into_string()
            .map_err(|_| INVALID_PAGE)?;
        Ok(Panel {
            navigate: "verify".into(),
            next: html,
            actions: vec![action],
            ..Default::default()
        })
    }
    pub(super) fn avatar_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        self.check_avatar(key)?;
        if op == "avatar.crop" {
            self.avatar.draft.as_mut().ok_or(STALE)?.tune(arg)?;
            self.avatar.token = Uuid::new_v4();
            return self.crop_panel();
        }
        if self.online(async |s| s.account().await)?.avatar_id != self.avatar.id {
            return Err("另一设备已更新头像，请取消并重新打开账号中心");
        }
        let saved = match op {
            "avatar.remove" => {
                self.online(async |s| s.remove_avatar().await)?;
                false
            }
            "avatar.save" | "avatar.verified" => {
                let data = self.avatar.draft.as_ref().ok_or(STALE)?.jpeg.clone();
                let proof = if op == "avatar.verified" {
                    Some(Proof::parse(value)?)
                } else {
                    None
                };
                let result = self.online(async |s| s.save_avatar(&data, proof.as_ref()).await);
                match result {
                    Ok(_) => true,
                    Err(CAPTCHA) if proof.is_none() => {
                        return self.verify_action(
                            "avatar",
                            Cmd::new("上传头像", "avatar.verified").key(key),
                        );
                    }
                    Err(e) => return Err(e),
                }
            }
            _ => return Err(INVALID_PAGE),
        };
        self.avatar = Default::default();
        let refreshed = self.profile();
        if !self.active() {
            return Err(SIGN_IN);
        }
        let mut p = refreshed.unwrap_or_else(|_| Panel {
            title: "账号中心".into(),
            flags: 21,
            actions: vec![Cmd::new("刷新", "account")],
            ..Default::default()
        });
        p.note = if saved {
            "头像已更新"
        } else {
            "已恢复默认头像"
        }
        .into();
        Ok(p)
    }
}
