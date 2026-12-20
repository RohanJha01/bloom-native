//! Hardware-accelerated Direct2D 1.1 + DirectWrite + DirectComposition renderer
//! with explicit DXGI low-power (iGPU) adapter selection and cached album art.

use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
    D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory5, IDWriteFontCollection,
    IDWriteFontCollection1, IDWriteFontSetBuilder1, IDWriteInMemoryFontFileLoader,
    IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
};

const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2, IDXGIFactory6,
    IDXGISurface, IDXGISwapChain1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

use crate::ui::island_ui::IslandUi;

pub struct TextFormats {
    pub clock: IDWriteTextFormat,
    pub stat: IDWriteTextFormat,
    pub stat_right: IDWriteTextFormat,
    pub tile_title: IDWriteTextFormat,
    pub tile_sub: IDWriteTextFormat,
    pub cc_title: IDWriteTextFormat,
    pub cc_sub: IDWriteTextFormat,
    pub slider_label: IDWriteTextFormat,
    pub slider_val: IDWriteTextFormat,
    pub cal_month: IDWriteTextFormat,
    pub cal_dow: IDWriteTextFormat,
    pub cal_day: IDWriteTextFormat,
    pub timer_hint: IDWriteTextFormat,
    pub timer_big: IDWriteTextFormat,
    pub button_bold: IDWriteTextFormat,
    pub preset: IDWriteTextFormat,
    pub agent_status: IDWriteTextFormat,
    pub agent_elapsed: IDWriteTextFormat,
    pub media_title: IDWriteTextFormat,
    pub media_sub: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub small_center: IDWriteTextFormat,
    pub small_right: IDWriteTextFormat,
    pub heading: IDWriteTextFormat,
    pub metric_big: IDWriteTextFormat,
    pub metric_compact: IDWriteTextFormat,
    _font_collection: Option<IDWriteFontCollection>,
    _font_loader: Option<(IDWriteFactory5, IDWriteInMemoryFontFileLoader)>,
}

impl Drop for TextFormats {
    fn drop(&mut self) {
        if let Some((factory5, loader)) = self._font_loader.take() {
            unsafe {
                let _ = factory5.UnregisterFontFileLoader(&loader);
            }
        }
    }
}

fn load_bundled_inter(
    factory: &IDWriteFactory,
) -> Result<(
    IDWriteFactory5,
    IDWriteInMemoryFontFileLoader,
    IDWriteFontCollection,
)> {
    unsafe {
        let factory5: IDWriteFactory5 = factory.cast()?;
        let loader: IDWriteInMemoryFontFileLoader = factory5.CreateInMemoryFontFileLoader()?;
        factory5.RegisterFontFileLoader(&loader)?;
        let result = (|| -> Result<IDWriteFontCollection> {
            let builder: IDWriteFontSetBuilder1 = factory5.CreateFontSetBuilder()?;
            for bytes in [INTER_REGULAR, INTER_MEDIUM, INTER_SEMIBOLD] {
                let file = loader.CreateInMemoryFontFileReference(
                    &factory5,
                    bytes.as_ptr().cast(),
                    bytes.len() as u32,
                    None,
                )?;
                builder.AddFontFile(&file)?;
            }
            let font_set = builder.CreateFontSet()?;
            let col1: IDWriteFontCollection1 =
                factory5.CreateFontCollectionFromFontSet(&font_set)?;
            col1.cast()
        })();
        match result {
            Ok(col) => Ok((factory5, loader, col)),
            Err(err) => {
                let _ = factory5.UnregisterFontFileLoader(&loader);
                Err(err)
            }
        }
    }
}

fn pick_ui_font_family(factory: &IDWriteFactory) -> windows::core::PCWSTR {
    unsafe {
        let mut collection = None;
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_ok()
        {
            if let Some(col) = collection {
                for name in [
                    w!("Inter"),
                    w!("Inter Variable"),
                    w!("Segoe UI Variable Text"),
                    w!("Segoe UI"),
                ] {
                    let mut idx = 0u32;
                    let mut exists = windows::core::BOOL(0);
                    if col.FindFamilyName(name, &mut idx, &mut exists).is_ok() && exists.as_bool() {
                        return name;
                    }
                }
            }
        }
    }
    w!("Segoe UI")
}

impl TextFormats {
    fn make(
        factory: &IDWriteFactory,
        collection: Option<&IDWriteFontCollection>,
        family: windows::core::PCWSTR,
        size: f32,
        weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
        align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        unsafe {
            let fmt = factory.CreateTextFormat(
                family,
                collection,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            fmt.SetTextAlignment(align)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(fmt)
        }
    }

    pub fn new(factory: &IDWriteFactory) -> Result<Self> {
        let (font_loader, font_collection, fam) = match load_bundled_inter(factory) {
            Ok((f5, loader, col)) => (Some((f5, loader)), Some(col), w!("Inter")),
            Err(_) => (None, None, pick_ui_font_family(factory)),
        };
        let col = font_collection.as_ref();
        Ok(Self {
            clock: Self::make(
                factory,
                col,
                fam,
                13.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            stat: Self::make(
                factory,
                col,
                fam,
                11.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            stat_right: Self::make(
                factory,
                col,
                fam,
                11.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            tile_title: Self::make(
                factory,
                col,
                fam,
                11.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            tile_sub: Self::make(
                factory,
                col,
                fam,
                9.5,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            cc_title: Self::make(
                factory,
                col,
                fam,
                9.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            cc_sub: Self::make(
                factory,
                col,
                fam,
                8.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            slider_label: Self::make(
                factory,
                col,
                fam,
                9.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            slider_val: Self::make(
                factory,
                col,
                fam,
                9.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            cal_month: Self::make(
                factory,
                col,
                fam,
                13.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            cal_dow: Self::make(
                factory,
                col,
                fam,
                9.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            cal_day: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            timer_hint: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            timer_big: Self::make(
                factory,
                col,
                fam,
                36.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            button_bold: Self::make(
                factory,
                col,
                fam,
                12.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            preset: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            agent_status: Self::make(
                factory,
                col,
                fam,
                12.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            agent_elapsed: Self::make(
                factory,
                col,
                fam,
                12.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            media_title: Self::make(
                factory,
                col,
                fam,
                12.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            media_sub: Self::make(
                factory,
                col,
                fam,
                11.0,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            small: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            small_center: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?,
            small_right: Self::make(
                factory,
                col,
                fam,
                10.0,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )?,
            heading: Self::make(
                factory,
                col,
                fam,
                12.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            metric_big: Self::make(
                factory,
                col,
                fam,
                20.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            metric_compact: Self::make(
                factory,
                col,
                fam,
                15.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?,
            _font_collection: font_collection,
            _font_loader: font_loader,
        })
    }
}

/// Reusable low-power D3D11 + Direct2D 1.1 + DirectWrite + DirectComposition surface.
pub struct DCompSurface {
    pub hwnd: HWND,
    #[allow(dead_code)]
    d3d_device: ID3D11Device,
    #[allow(dead_code)]
    d3d_context: ID3D11DeviceContext,
    #[allow(dead_code)]
    dxgi_factory: IDXGIFactory2,
    pub swap_chain: IDXGISwapChain1,
    pub d2d_factory: ID2D1Factory1,
    #[allow(dead_code)]
    d2d_device: ID2D1Device,
    pub d2d_ctx: ID2D1DeviceContext,
    pub target_bitmap: Option<ID2D1Bitmap1>,
    #[allow(dead_code)]
    dwrite_factory: IDWriteFactory,
    pub text_formats: TextFormats,
    pub dcomp_device: IDCompositionDevice,
    #[allow(dead_code)]
    dcomp_target: IDCompositionTarget,
    #[allow(dead_code)]
    dcomp_visual: IDCompositionVisual,
    pub adapter_name: String,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: f32,
}

impl DCompSurface {
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, dpi: f32) -> Result<Self> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let dpi = dpi.max(48.0);

        unsafe {
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let (d3d_device, d3d_context, adapter_name) = create_low_power_device(&dxgi_factory)?;
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            Self::from_shared_resources(
                hwnd,
                width_px,
                height_px,
                dpi,
                d3d_device,
                d3d_context,
                dxgi_factory,
                dxgi_device,
                d2d_factory,
                d2d_device,
                dwrite_factory,
                dcomp_device,
                adapter_name,
            )
        }
    }

    /// Creates a lightweight composition surface sharing the parent's iGPU D3D11/D2D/DWrite/DComp devices.
    pub fn new_shared(
        parent: &DCompSurface,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi: f32,
    ) -> Result<Self> {
        unsafe {
            let dxgi_device: IDXGIDevice = parent.d3d_device.cast()?;
            Self::from_shared_resources(
                hwnd,
                width_px.max(1),
                height_px.max(1),
                dpi.max(48.0),
                parent.d3d_device.clone(),
                parent.d3d_context.clone(),
                parent.dxgi_factory.clone(),
                dxgi_device,
                parent.d2d_factory.clone(),
                parent.d2d_device.clone(),
                parent.dwrite_factory.clone(),
                parent.dcomp_device.clone(),
                parent.adapter_name.clone(),
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn from_shared_resources(
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi: f32,
        d3d_device: ID3D11Device,
        d3d_context: ID3D11DeviceContext,
        dxgi_factory: IDXGIFactory2,
        dxgi_device: IDXGIDevice,
        d2d_factory: ID2D1Factory1,
        d2d_device: ID2D1Device,
        dwrite_factory: IDWriteFactory,
        dcomp_device: IDCompositionDevice,
        adapter_name: String,
    ) -> Result<Self> {
        let d2d_ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        d2d_ctx.SetDpi(dpi, dpi);
        d2d_ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        d2d_ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width_px,
            Height: height_px,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swap_chain =
            dxgi_factory.CreateSwapChainForComposition(&dxgi_device, &swap_desc, None)?;

        let dcomp_target = dcomp_device.CreateTargetForHwnd(hwnd, true)?;
        let dcomp_visual = dcomp_device.CreateVisual()?;
        dcomp_visual.SetContent(&swap_chain)?;
        dcomp_target.SetRoot(&dcomp_visual)?;
        dcomp_device.Commit()?;

        let text_formats = TextFormats::new(&dwrite_factory)?;

        let mut surface = Self {
            hwnd,
            d3d_device,
            d3d_context,
            dxgi_factory,
            swap_chain,
            d2d_factory,
            d2d_device,
            d2d_ctx,
            target_bitmap: None,
            dwrite_factory,
            text_formats,
            dcomp_device,
            dcomp_target,
            dcomp_visual,
            adapter_name,
            width_px,
            height_px,
            dpi,
        };
        surface.bind_backbuffer()?;
        Ok(surface)
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi: f32) -> Result<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        let dpi = dpi.max(48.0);
        if self.width_px == width_px && self.height_px == height_px && (self.dpi - dpi).abs() < 0.1
        {
            return Ok(());
        }

        unsafe {
            self.d2d_ctx.SetTarget(None);
            self.target_bitmap = None;
            self.swap_chain.ResizeBuffers(
                2,
                width_px,
                height_px,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
            self.width_px = width_px;
            self.height_px = height_px;
            self.dpi = dpi;
            self.d2d_ctx.SetDpi(dpi, dpi);
            self.bind_backbuffer()?;
            self.dcomp_device.Commit()?;
        }
        Ok(())
    }

    pub fn render_with(
        &mut self,
        draw: impl FnOnce(&ID2D1Factory1, &ID2D1DeviceContext, &TextFormats) -> Result<()>,
    ) -> Result<()> {
        let Some(ref target) = self.target_bitmap else {
            return Ok(());
        };
        unsafe {
            self.d2d_ctx.SetTarget(target);
            self.d2d_ctx.BeginDraw();
            let draw_result = draw(&self.d2d_factory, &self.d2d_ctx, &self.text_formats);
            let end_result = self.d2d_ctx.EndDraw(None, None);
            draw_result?;
            end_result?;
            self.swap_chain.Present(0, DXGI_PRESENT(0)).ok()?;
            self.dcomp_device.Commit()?;
        }
        Ok(())
    }

    fn bind_backbuffer(&mut self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let bitmap = self
                .d2d_ctx
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.d2d_ctx.SetTarget(&bitmap);
            self.target_bitmap = Some(bitmap);
        }
        Ok(())
    }
}

pub struct GpuRenderer {
    surface: DCompSurface,
    album_art: Option<(String, ID2D1Bitmap1)>,
}

impl GpuRenderer {
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, dpi: f32) -> Result<Self> {
        Ok(Self {
            surface: DCompSurface::new(hwnd, width_px, height_px, dpi)?,
            album_art: None,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.surface.adapter_name
    }

    pub fn surface(&self) -> &DCompSurface {
        &self.surface
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi: f32) -> Result<()> {
        self.surface.resize(width_px, height_px, dpi)
    }

    pub fn render(&mut self, ui: &IslandUi) -> Result<()> {
        self.sync_album_art(ui);
        let art_ref = self.album_art.as_ref().map(|(_, bmp)| bmp);
        let result = self
            .surface
            .render_with(|factory, ctx, tf| ui.draw(factory, ctx, tf, art_ref));
        match result {
            Ok(()) => Ok(()),
            Err(err)
                if err.code() == DXGI_ERROR_DEVICE_REMOVED
                    || err.code() == DXGI_ERROR_DEVICE_RESET =>
            {
                let rebuilt = DCompSurface::new(
                    self.surface.hwnd,
                    self.surface.width_px,
                    self.surface.height_px,
                    self.surface.dpi,
                )?;
                self.surface = rebuilt;
                self.album_art = None;
                self.sync_album_art(ui);
                let art_ref = self.album_art.as_ref().map(|(_, bmp)| bmp);
                self.surface
                    .render_with(|factory, ctx, tf| ui.draw(factory, ctx, tf, art_ref))
            }
            Err(err) => Err(err),
        }
    }

    fn sync_album_art(&mut self, ui: &IslandUi) {
        let Some((key, w, h, rgba)) = ui.artwork_payload() else {
            self.album_art = None;
            return;
        };
        if self
            .album_art
            .as_ref()
            .is_some_and(|(cached_key, _)| cached_key == key)
        {
            return;
        }
        if let Ok(bitmap) = upload_rgba_bitmap(&self.surface.d2d_ctx, w, h, rgba) {
            self.album_art = Some((key.to_string(), bitmap));
        }
    }
}

fn upload_rgba_bitmap(
    ctx: &ID2D1DeviceContext,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<ID2D1Bitmap1> {
    let expected = (width as usize) * (height as usize) * 4;
    let mut bgra = Vec::with_capacity(expected);
    for px in rgba.chunks_exact(4).take((width * height) as usize) {
        let a = px[3] as u32;
        let r = (px[0] as u32 * a / 255) as u8;
        let g = (px[1] as u32 * a / 255) as u8;
        let b = (px[2] as u32 * a / 255) as u8;
        bgra.push(b);
        bgra.push(g);
        bgra.push(r);
        bgra.push(px[3]);
    }
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width, height };
    unsafe { ctx.CreateBitmap(size, Some(bgra.as_ptr().cast()), width * 4, &props) }
}

fn select_low_power_adapter(factory: &IDXGIFactory2) -> Option<(IDXGIAdapter1, String)> {
    unsafe {
        let factory6: IDXGIFactory6 = factory.cast().ok()?;
        let mut index = 0u32;
        while let Ok(adapter) = factory6
            .EnumAdapterByGpuPreference::<IDXGIAdapter1>(index, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
        {
            if let Ok(desc) = adapter.GetDesc1() {
                let is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
                if !is_software {
                    let name = utf16_null_terminated_to_string(&desc.Description);
                    return Some((adapter, name));
                }
            }
            index += 1;
        }
        None
    }
}

fn create_low_power_device(
    factory: &IDXGIFactory2,
) -> Result<(ID3D11Device, ID3D11DeviceContext, String)> {
    let feature_levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;

    unsafe {
        if let Some((adapter1, name)) = select_low_power_adapter(factory) {
            let adapter: IDXGIAdapter = adapter1.cast()?;
            let mut device = None;
            let mut context = None;
            let hr = D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            );
            if hr.is_ok() {
                if let (Some(d), Some(c)) = (device, context) {
                    return Ok((d, c, name));
                }
            }
        }

        let mut device = None;
        let mut context = None;
        if D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            flags,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .is_ok()
        {
            if let (Some(d), Some(c)) = (device, context) {
                return Ok((d, c, "Hardware GPU".to_string()));
            }
        }

        let mut warp_device = None;
        let mut warp_context = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            flags,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut warp_device),
            None,
            Some(&mut warp_context),
        )?;
        Ok((
            warp_device.expect("WARP device"),
            warp_context.expect("WARP context"),
            "WARP Software".to_string(),
        ))
    }
}

fn utf16_null_terminated_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_inter_loads_into_directwrite() {
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("dwrite factory") };
        let formats = TextFormats::new(&factory).expect("text formats");
        let col = formats
            ._font_collection
            .as_ref()
            .expect("bundled Inter font collection must load");
        let mut idx = 0u32;
        let mut exists = windows::core::BOOL(0);
        unsafe {
            col.FindFamilyName(w!("Inter"), &mut idx, &mut exists)
                .expect("FindFamilyName");
        }
        assert!(
            exists.as_bool(),
            "Inter family must exist in bundled collection"
        );
    }
}
