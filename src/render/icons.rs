//! Crisp Direct2D vector icons for the native Bloom Dynamic Island.

use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
    D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows_numerics::Vector2;

fn round_stroke(factory: &ID2D1Factory1) -> Result<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES1 {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 1.0,
        ..Default::default()
    };
    unsafe { Ok(factory.CreateStrokeStyle(&props, None)?.into()) }
}

fn brush(ctx: &ID2D1DeviceContext, color: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
    unsafe { ctx.CreateSolidColorBrush(&color, None) }
}

pub fn draw_wifi(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    connected: bool,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let base_y = cy + 4.5;
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: base_y },
                radiusX: 1.25,
                radiusY: 1.25,
            },
            &b,
        );
        for r in [4.2f32, 7.6] {
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            let dx = r * 0.72;
            let dy = r * 0.69;
            sink.BeginFigure(
                Vector2 {
                    X: cx - dx,
                    Y: base_y - dy,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 {
                    X: cx + dx,
                    Y: base_y - dy,
                },
                size: D2D_SIZE_F {
                    width: r,
                    height: r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(&geom, &b, 1.5, &stroke);
        }
        if !connected {
            ctx.DrawLine(
                Vector2 {
                    X: cx - 6.0,
                    Y: cy - 5.5,
                },
                Vector2 {
                    X: cx + 6.0,
                    Y: cy + 6.0,
                },
                &b,
                1.5,
                &stroke,
            );
        }
    }
    Ok(())
}

pub fn draw_bluetooth(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - 3.6,
                Y: cy - 3.2,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddLine(Vector2 {
            X: cx + 3.6,
            Y: cy + 3.2,
        });
        sink.AddLine(Vector2 { X: cx, Y: cy + 6.5 });
        sink.AddLine(Vector2 { X: cx, Y: cy - 6.5 });
        sink.AddLine(Vector2 {
            X: cx + 3.6,
            Y: cy - 3.2,
        });
        sink.AddLine(Vector2 {
            X: cx - 3.6,
            Y: cy + 3.2,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.45, &stroke);
    }
    Ok(())
}

pub fn draw_dock_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 7.5,
                    top: cy - 2.5,
                    right: cx + 7.5,
                    bottom: cy + 4.5,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_notch_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        ctx.DrawLine(
            Vector2 {
                X: cx - 7.5,
                Y: cy - 3.2,
            },
            Vector2 {
                X: cx + 7.5,
                Y: cy - 3.2,
            },
            &b,
            1.4,
            &stroke,
        );
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 4.2,
                    top: cy - 3.2,
                    right: cx + 4.2,
                    bottom: cy + 2.8,
                },
                radiusX: 2.0,
                radiusY: 2.0,
            },
            &b,
            1.3,
            None,
        );
    }
    Ok(())
}

pub fn draw_chevron(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    right: bool,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    let dir = if right { 1.0 } else { -1.0 };
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - dir * size * 0.45,
                Y: cy - size,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddLine(Vector2 {
            X: cx + dir * size * 0.45,
            Y: cy,
        });
        sink.AddLine(Vector2 {
            X: cx - dir * size * 0.45,
            Y: cy + size,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.45, &stroke);
    }
    Ok(())
}

pub fn draw_moon_scaled(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    // Exact Lucide `Moon` path: M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z
    let s = size / 24.0;
    let pt = |x: f32, y: f32| Vector2 {
        X: cx + (x - 12.0) * s,
        Y: cy + (y - 12.0) * s,
    };
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    let sw = (2.1f32 * s).max(1.15);
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(pt(12.0, 3.0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(21.0, 12.0),
            size: D2D_SIZE_F {
                width: 6.0 * s,
                height: 6.0 * s,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(12.0, 3.0),
            size: D2D_SIZE_F {
                width: 9.0 * s,
                height: 9.0 * s,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, sw, &stroke);
    }
    Ok(())
}

pub fn draw_moon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    draw_moon_scaled(factory, ctx, cx, cy, 15.0, color)
}

pub fn draw_battery_saver(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 7.0,
                    top: cy - 4.2,
                    right: cx + 5.5,
                    bottom: cy + 4.2,
                },
                radiusX: 2.0,
                radiusY: 2.0,
            },
            &b,
            1.35,
            None,
        );
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx + 6.2,
                    top: cy - 1.8,
                    right: cx + 7.8,
                    bottom: cy + 1.8,
                },
                radiusX: 0.8,
                radiusY: 0.8,
            },
            &b,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx - 1.0, Y: cy },
                radiusX: 2.1,
                radiusY: 2.1,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_tray_grid(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        for (dx, dy) in [(-3.2f32, -3.2f32), (3.2, -3.2), (-3.2, 3.2), (3.2, 3.2)] {
            ctx.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + dx - 2.1,
                        top: cy + dy - 2.1,
                        right: cx + dx + 2.1,
                        bottom: cy + dy + 2.1,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                &b,
                1.25,
                None,
            );
        }
    }
    Ok(())
}

pub fn draw_bell(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - 5.5,
                Y: cy + 3.5,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddLine(Vector2 {
            X: cx - 4.2,
            Y: cy - 1.5,
        });
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 {
                X: cx + 4.2,
                Y: cy - 1.5,
            },
            size: D2D_SIZE_F {
                width: 4.3,
                height: 4.8,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.AddLine(Vector2 {
            X: cx + 5.5,
            Y: cy + 3.5,
        });
        sink.AddLine(Vector2 {
            X: cx - 5.5,
            Y: cy + 3.5,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.35, &stroke);
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy + 5.5 },
                radiusX: 1.3,
                radiusY: 1.3,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_gear(ctx: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: 2.6,
                radiusY: 2.6,
            },
            &b,
            1.35,
            None,
        );
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: 5.2,
                radiusY: 5.2,
            },
            &b,
            1.35,
            None,
        );
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            ctx.DrawLine(
                Vector2 {
                    X: cx + c * 5.2,
                    Y: cy + s * 5.2,
                },
                Vector2 {
                    X: cx + c * 7.2,
                    Y: cy + s * 7.2,
                },
                &b,
                1.5,
                None,
            );
        }
    }
    Ok(())
}

pub fn draw_restart(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx + 4.8,
                Y: cy - 3.6,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 {
                X: cx - 5.4,
                Y: cy - 1.2,
            },
            size: D2D_SIZE_F {
                width: 5.8,
                height: 5.8,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.45, &stroke);

        let arrow = factory.CreatePathGeometry()?;
        let s2 = arrow.Open()?;
        s2.BeginFigure(
            Vector2 {
                X: cx + 2.2,
                Y: cy - 6.2,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        s2.AddLine(Vector2 {
            X: cx + 5.2,
            Y: cy - 3.2,
        });
        s2.AddLine(Vector2 {
            X: cx + 1.8,
            Y: cy - 2.6,
        });
        s2.EndFigure(D2D1_FIGURE_END_OPEN);
        s2.Close()?;
        ctx.DrawGeometry(&arrow, &b, 1.4, &stroke);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn draw_battery_status(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    left: f32,
    cy: f32,
    percent: u8,
    charging: bool,
    plugged_in: bool,
    low_threshold: u8,
    border_base: D2D1_COLOR_F,
    alpha: f32,
) -> Result<()> {
    let w = 16.0;
    let h = 9.0;
    let top = cy - h * 0.5;
    let is_low = !charging && !plugged_in && percent <= low_threshold;
    let fill_color = if is_low {
        D2D1_COLOR_F {
            r: 0.96,
            g: 0.34,
            b: 0.32,
            a: 0.95 * alpha,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.290,
            g: 0.871,
            b: 0.502,
            a: 0.95 * alpha,
        }
    };
    let border = brush(
        ctx,
        D2D1_COLOR_F {
            r: border_base.r,
            g: border_base.g,
            b: border_base.b,
            a: border_base.a * 0.78 * alpha,
        },
    )?;
    let fill = brush(ctx, fill_color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left,
                    top,
                    right: left + w,
                    bottom: top + h,
                },
                radiusX: 2.2,
                radiusY: 2.2,
            },
            &border,
            1.1,
            None,
        );
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: left + w + 1.0,
                    top: cy - 1.8,
                    right: left + w + 2.4,
                    bottom: cy + 1.8,
                },
                radiusX: 0.7,
                radiusY: 0.7,
            },
            &border,
        );
        let pct = (f32::from(percent.min(100)) / 100.0).max(0.08);
        let inner_w = (w - 3.6) * pct;
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: left + 1.8,
                    top: top + 1.8,
                    right: left + 1.8 + inner_w,
                    bottom: top + h - 1.8,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            },
            &fill,
        );
        if charging || (plugged_in && percent < 100) {
            let bx = left + w * 0.5;
            let bolt = factory.CreatePathGeometry()?;
            let sink = bolt.Open()?;
            sink.BeginFigure(
                Vector2 {
                    X: bx + 0.9,
                    Y: cy - 3.9,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            sink.AddLine(Vector2 {
                X: bx - 2.2,
                Y: cy + 0.35,
            });
            sink.AddLine(Vector2 {
                X: bx - 0.1,
                Y: cy + 0.35,
            });
            sink.AddLine(Vector2 {
                X: bx - 0.9,
                Y: cy + 3.9,
            });
            sink.AddLine(Vector2 {
                X: bx + 2.2,
                Y: cy - 0.35,
            });
            sink.AddLine(Vector2 {
                X: bx + 0.1,
                Y: cy - 0.35,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let bolt_outline = brush(
                ctx,
                D2D1_COLOR_F {
                    r: 0.04,
                    g: 0.06,
                    b: 0.05,
                    a: 0.55 * alpha,
                },
            )?;
            let bolt_fill = brush(
                ctx,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.96 * alpha,
                },
            )?;
            ctx.DrawGeometry(&bolt, &bolt_outline, 0.9, None);
            ctx.FillGeometry(&bolt, &bolt_fill, None);
        }
    }
    Ok(())
}

pub fn draw_cpu_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 3.6,
                    top: cy - 3.6,
                    right: cx + 3.6,
                    bottom: cy + 3.6,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            },
            &b,
            1.1,
            None,
        );
        for d in [-2.0f32, 2.0] {
            ctx.DrawLine(
                Vector2 {
                    X: cx + d,
                    Y: cy - 5.6,
                },
                Vector2 {
                    X: cx + d,
                    Y: cy - 3.6,
                },
                &b,
                1.0,
                None,
            );
            ctx.DrawLine(
                Vector2 {
                    X: cx + d,
                    Y: cy + 3.6,
                },
                Vector2 {
                    X: cx + d,
                    Y: cy + 5.6,
                },
                &b,
                1.0,
                None,
            );
            ctx.DrawLine(
                Vector2 {
                    X: cx - 5.6,
                    Y: cy + d,
                },
                Vector2 {
                    X: cx - 3.6,
                    Y: cy + d,
                },
                &b,
                1.0,
                None,
            );
            ctx.DrawLine(
                Vector2 {
                    X: cx + 3.6,
                    Y: cy + d,
                },
                Vector2 {
                    X: cx + 5.6,
                    Y: cy + d,
                },
                &b,
                1.0,
                None,
            );
        }
    }
    Ok(())
}

pub fn draw_ram_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 5.5,
                    top: cy - 3.2,
                    right: cx + 5.5,
                    bottom: cy + 2.8,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            },
            &b,
            1.1,
            None,
        );
        ctx.DrawLine(
            Vector2 { X: cx - 5.0, Y: cy },
            Vector2 { X: cx + 5.0, Y: cy },
            &b,
            1.0,
            None,
        );
    }
    Ok(())
}

pub fn draw_volume_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    muted: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - 5.2,
                Y: cy - 2.0,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddLine(Vector2 {
            X: cx - 2.6,
            Y: cy - 2.0,
        });
        sink.AddLine(Vector2 {
            X: cx + 0.6,
            Y: cy - 5.0,
        });
        sink.AddLine(Vector2 {
            X: cx + 0.6,
            Y: cy + 5.0,
        });
        sink.AddLine(Vector2 {
            X: cx - 2.6,
            Y: cy + 2.0,
        });
        sink.AddLine(Vector2 {
            X: cx - 5.2,
            Y: cy + 2.0,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.3, &stroke);

        if muted {
            ctx.DrawLine(
                Vector2 {
                    X: cx + 2.8,
                    Y: cy - 2.2,
                },
                Vector2 {
                    X: cx + 6.4,
                    Y: cy + 2.2,
                },
                &b,
                1.35,
                &stroke,
            );
            ctx.DrawLine(
                Vector2 {
                    X: cx + 6.4,
                    Y: cy - 2.2,
                },
                Vector2 {
                    X: cx + 2.8,
                    Y: cy + 2.2,
                },
                &b,
                1.35,
                &stroke,
            );
        } else {
            let wave = factory.CreatePathGeometry()?;
            let s2 = wave.Open()?;
            s2.BeginFigure(
                Vector2 {
                    X: cx + 3.2,
                    Y: cy - 2.6,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            s2.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 {
                    X: cx + 3.2,
                    Y: cy + 2.6,
                },
                size: D2D_SIZE_F {
                    width: 3.0,
                    height: 3.0,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            s2.EndFigure(D2D1_FIGURE_END_OPEN);
            s2.Close()?;
            ctx.DrawGeometry(&wave, &b, 1.25, &stroke);
        }
    }
    Ok(())
}

pub fn draw_sun_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: 2.8,
                radiusY: 2.8,
            },
            &b,
            1.25,
            None,
        );
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = a.sin_cos();
            ctx.DrawLine(
                Vector2 {
                    X: cx + c * 4.5,
                    Y: cy + s * 4.5,
                },
                Vector2 {
                    X: cx + c * 6.4,
                    Y: cy + s * 6.4,
                },
                &b,
                1.25,
                None,
            );
        }
    }
    Ok(())
}

pub fn draw_play(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - size * 0.42,
                Y: cy - size * 0.58,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(Vector2 {
            X: cx + size * 0.62,
            Y: cy,
        });
        sink.AddLine(Vector2 {
            X: cx - size * 0.42,
            Y: cy + size * 0.58,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        ctx.FillGeometry(&geom, &b, None);
    }
    Ok(())
}

pub fn draw_pause(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let bar_w = (size * 0.30).max(2.5);
    let half_h = size * 0.55;
    unsafe {
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - bar_w - 2.0,
                    top: cy - half_h,
                    right: cx - 2.0,
                    bottom: cy + half_h,
                },
                radiusX: 1.2,
                radiusY: 1.2,
            },
            &b,
        );
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx + 2.0,
                    top: cy - half_h,
                    right: cx + bar_w + 2.0,
                    bottom: cy + half_h,
                },
                radiusX: 1.2,
                radiusY: 1.2,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_skip(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    next: bool,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let dir = if next { 1.0 } else { -1.0 };
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - dir * 5.0,
                Y: cy - 5.2,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        sink.AddLine(Vector2 {
            X: cx + dir * 2.8,
            Y: cy,
        });
        sink.AddLine(Vector2 {
            X: cx - dir * 5.0,
            Y: cy + 5.2,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        ctx.FillGeometry(&geom, &b, None);
        ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx + dir * 3.8 - 1.0,
                    top: cy - 5.2,
                    right: cx + dir * 3.8 + 1.0,
                    bottom: cy + 5.2,
                },
                radiusX: 0.8,
                radiusY: 0.8,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_wifi_signal(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    signal: u32,
    color: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
) -> Result<()> {
    let active_b = brush(ctx, color)?;
    let muted_b = brush(ctx, muted)?;
    let stroke = round_stroke(factory)?;
    let base_y = cy + 4.8;
    unsafe {
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: base_y },
                radiusX: 1.2,
                radiusY: 1.2,
            },
            if signal > 0 { &active_b } else { &muted_b },
        );
        for (i, r) in [3.6f32, 6.2, 8.8].iter().enumerate() {
            let threshold = (i as u32 + 1) * 25;
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            let dx = r * 0.72;
            let dy = r * 0.69;
            sink.BeginFigure(
                Vector2 {
                    X: cx - dx,
                    Y: base_y - dy,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 {
                    X: cx + dx,
                    Y: base_y - dy,
                },
                size: D2D_SIZE_F {
                    width: *r,
                    height: *r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(
                &geom,
                if signal >= threshold {
                    &active_b
                } else {
                    &muted_b
                },
                1.35,
                &stroke,
            );
        }
    }
    Ok(())
}

pub fn draw_lock(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 3.6,
                    top: cy - 0.8,
                    right: cx + 3.6,
                    bottom: cy + 4.4,
                },
                radiusX: 1.2,
                radiusY: 1.2,
            },
            &b,
            1.15,
            None,
        );
        let shackle = factory.CreatePathGeometry()?;
        let sink = shackle.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - 2.2,
                Y: cy - 0.8,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: Vector2 {
                X: cx + 2.2,
                Y: cy - 0.8,
            },
            size: D2D_SIZE_F {
                width: 2.2,
                height: 3.0,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&shackle, &b, 1.15, &stroke);
    }
    Ok(())
}

pub fn draw_device_kind(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    kind: &str,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        match kind {
            "audio" => {
                let arch = factory.CreatePathGeometry()?;
                let sink = arch.Open()?;
                sink.BeginFigure(
                    Vector2 {
                        X: cx - 5.2,
                        Y: cy + 1.0,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 {
                        X: cx + 5.2,
                        Y: cy + 1.0,
                    },
                    size: D2D_SIZE_F {
                        width: 5.2,
                        height: 5.2,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&arch, &b, 1.35, &stroke);
                for dx in [-5.0f32, 5.0] {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx + dx - 1.5,
                                top: cy + 0.5,
                                right: cx + dx + 1.5,
                                bottom: cy + 5.2,
                            },
                            radiusX: 1.2,
                            radiusY: 1.2,
                        },
                        &b,
                    );
                }
            }
            "keyboard" => {
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 6.5,
                            top: cy - 3.6,
                            right: cx + 6.5,
                            bottom: cy + 3.6,
                        },
                        radiusX: 1.4,
                        radiusY: 1.4,
                    },
                    &b,
                    1.2,
                    None,
                );
                ctx.DrawLine(
                    Vector2 {
                        X: cx - 3.5,
                        Y: cy + 1.2,
                    },
                    Vector2 {
                        X: cx + 3.5,
                        Y: cy + 1.2,
                    },
                    &b,
                    1.1,
                    &stroke,
                );
            }
            "mouse" => {
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 3.8,
                            top: cy - 5.5,
                            right: cx + 3.8,
                            bottom: cy + 5.5,
                        },
                        radiusX: 3.6,
                        radiusY: 3.6,
                    },
                    &b,
                    1.25,
                    None,
                );
                ctx.DrawLine(
                    Vector2 { X: cx, Y: cy - 3.0 },
                    Vector2 { X: cx, Y: cy - 0.5 },
                    &b,
                    1.2,
                    &stroke,
                );
            }
            "phone" => {
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 3.6,
                            top: cy - 5.8,
                            right: cx + 3.6,
                            bottom: cy + 5.8,
                        },
                        radiusX: 1.4,
                        radiusY: 1.4,
                    },
                    &b,
                    1.2,
                    None,
                );
            }
            "computer" => {
                ctx.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 5.5,
                            top: cy - 4.0,
                            right: cx + 5.5,
                            bottom: cy + 2.5,
                        },
                        radiusX: 1.2,
                        radiusY: 1.2,
                    },
                    &b,
                    1.2,
                    None,
                );
                ctx.DrawLine(
                    Vector2 {
                        X: cx - 7.0,
                        Y: cy + 4.4,
                    },
                    Vector2 {
                        X: cx + 7.0,
                        Y: cy + 4.4,
                    },
                    &b,
                    1.3,
                    &stroke,
                );
            }
            "usb" => {
                ctx.DrawLine(
                    Vector2 { X: cx, Y: cy - 5.5 },
                    Vector2 { X: cx, Y: cy + 5.5 },
                    &b,
                    1.3,
                    &stroke,
                );
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: cx, Y: cy + 4.8 },
                        radiusX: 1.8,
                        radiusY: 1.8,
                    },
                    &b,
                );
            }
            _ => draw_bluetooth(factory, ctx, cx, cy, color)?,
        }
    }
    Ok(())
}

pub fn draw_close_x(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    half: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        ctx.DrawLine(
            Vector2 {
                X: cx - half,
                Y: cy - half,
            },
            Vector2 {
                X: cx + half,
                Y: cy + half,
            },
            &b,
            1.4,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx + half,
                Y: cy - half,
            },
            Vector2 {
                X: cx - half,
                Y: cy + half,
            },
            &b,
            1.4,
            &stroke,
        );
    }
    Ok(())
}

pub fn draw_palette(ctx: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: 6.0,
                radiusY: 5.5,
            },
            &b,
            1.3,
            None,
        );
        for (dx, dy) in [(-2.4f32, -1.5f32), (0.5, -2.5), (2.8, -0.4)] {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 {
                        X: cx + dx,
                        Y: cy + dy,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                &b,
            );
        }
    }
    Ok(())
}

pub fn draw_info(ctx: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: 6.0,
                radiusY: 6.0,
            },
            &b,
            1.3,
            None,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy - 2.6 },
                radiusX: 0.9,
                radiusY: 0.9,
            },
            &b,
        );
        ctx.DrawLine(
            Vector2 { X: cx, Y: cy - 0.5 },
            Vector2 { X: cx, Y: cy + 3.2 },
            &b,
            1.35,
            None,
        );
    }
    Ok(())
}

pub fn draw_music_note(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        ctx.DrawLine(
            Vector2 {
                X: cx + 2.0,
                Y: cy - 5.0,
            },
            Vector2 {
                X: cx + 2.0,
                Y: cy + 3.0,
            },
            &b,
            1.4,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx + 2.0,
                Y: cy - 5.0,
            },
            Vector2 {
                X: cx + 5.2,
                Y: cy - 3.6,
            },
            &b,
            1.4,
            &stroke,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 {
                    X: cx - 0.4,
                    Y: cy + 3.2,
                },
                radiusX: 2.5,
                radiusY: 2.0,
            },
            &b,
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_open_weather_cloud(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    s: f32,
    start: (f32, f32),
    end: (f32, f32),
    b: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    sw: f32,
) -> Result<()> {
    let pt = |x: f32, y: f32| Vector2 {
        X: cx + (x - 12.0) * s,
        Y: cy + (y - 12.0) * s,
    };
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(pt(start.0, start.1), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(15.71, 8.0),
            size: D2D_SIZE_F {
                width: 7.0 * s,
                height: 7.0 * s,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        sink.AddLine(pt(17.5, 8.0));
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: pt(end.0, end.1),
            size: D2D_SIZE_F {
                width: 4.5 * s,
                height: 4.5 * s,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, b, sw, stroke);
    }
    Ok(())
}

pub fn draw_weather_kind(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    kind: crate::core::weather::WeatherKind,
    color: D2D1_COLOR_F,
) -> Result<()> {
    use crate::core::weather::WeatherKind;
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    let draw_lucide_lines = |s: f32, sw: f32, segs: &[(f32, f32, f32, f32)]| unsafe {
        for &(x1, y1, x2, y2) in segs {
            ctx.DrawLine(
                Vector2 {
                    X: cx + (x1 - 12.0) * s,
                    Y: cy + (y1 - 12.0) * s,
                },
                Vector2 {
                    X: cx + (x2 - 12.0) * s,
                    Y: cy + (y2 - 12.0) * s,
                },
                &b,
                sw,
                &stroke,
            );
        }
    };

    unsafe {
        match kind {
            WeatherKind::ClearDay => {
                // Exact Lucide `Sun` (size = 14.5)
                let s = 14.5 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                ctx.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: cx, Y: cy },
                        radiusX: 4.0 * s,
                        radiusY: 4.0 * s,
                    },
                    &b,
                    sw,
                    None,
                );
                draw_lucide_lines(
                    s,
                    sw,
                    &[
                        (12.0, 2.0, 12.0, 4.0),
                        (12.0, 20.0, 12.0, 22.0),
                        (2.0, 12.0, 4.0, 12.0),
                        (20.0, 12.0, 22.0, 12.0),
                        (4.93, 4.93, 6.34, 6.34),
                        (17.66, 17.66, 19.07, 19.07),
                        (6.34, 17.66, 4.93, 19.07),
                        (19.07, 4.93, 17.66, 6.34),
                    ],
                );
            }
            WeatherKind::ClearNight => draw_moon_scaled(factory, ctx, cx, cy, 13.5, color)?,
            WeatherKind::PartlyCloudy => {
                // Exact Lucide `CloudSun` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                let pt = |x: f32, y: f32| Vector2 {
                    X: cx + (x - 12.0) * s,
                    Y: cy + (y - 12.0) * s,
                };
                draw_lucide_lines(
                    s,
                    sw,
                    &[
                        (12.0, 2.0, 12.0, 4.0),
                        (4.93, 4.93, 6.34, 6.34),
                        (20.0, 12.0, 22.0, 12.0),
                        (19.07, 4.93, 17.66, 6.34),
                    ],
                );
                let sun = factory.CreatePathGeometry()?;
                let ss = sun.Open()?;
                ss.BeginFigure(pt(15.947, 12.65), D2D1_FIGURE_BEGIN_HOLLOW);
                ss.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(8.56, 10.02),
                    size: D2D_SIZE_F {
                        width: 4.0 * s,
                        height: 4.0 * s,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                ss.EndFigure(D2D1_FIGURE_END_OPEN);
                ss.Close()?;
                ctx.DrawGeometry(&sun, &b, sw, &stroke);

                let cloud = factory.CreatePathGeometry()?;
                let cs = cloud.Open()?;
                cs.BeginFigure(pt(13.0, 22.0), D2D1_FIGURE_BEGIN_HOLLOW);
                cs.AddLine(pt(7.0, 22.0));
                cs.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(11.9, 16.0),
                    size: D2D_SIZE_F {
                        width: 5.0 * s,
                        height: 5.0 * s,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_LARGE,
                });
                cs.AddLine(pt(13.0, 16.0));
                cs.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(13.0, 22.0),
                    size: D2D_SIZE_F {
                        width: 3.0 * s,
                        height: 3.0 * s,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                cs.EndFigure(D2D1_FIGURE_END_CLOSED);
                cs.Close()?;
                ctx.DrawGeometry(&cloud, &b, sw, &stroke);
            }
            WeatherKind::Cloudy => {
                // Exact Lucide `Cloud` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                let pt = |x: f32, y: f32| Vector2 {
                    X: cx + (x - 12.0) * s,
                    Y: cy + (y - 12.0) * s,
                };
                let geom = factory.CreatePathGeometry()?;
                let sink = geom.Open()?;
                sink.BeginFigure(pt(17.5, 19.0), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(pt(9.0, 19.0));
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(15.71, 10.0),
                    size: D2D_SIZE_F {
                        width: 7.0 * s,
                        height: 7.0 * s,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_LARGE,
                });
                sink.AddLine(pt(17.5, 10.0));
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(17.5, 19.0),
                    size: D2D_SIZE_F {
                        width: 4.5 * s,
                        height: 4.5 * s,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                ctx.DrawGeometry(&geom, &b, sw, &stroke);
            }
            WeatherKind::Fog => {
                // Exact Lucide `CloudFog` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                draw_open_weather_cloud(
                    factory,
                    ctx,
                    cx,
                    cy,
                    s,
                    (4.0, 14.899),
                    (20.0, 16.242),
                    &b,
                    &stroke,
                    sw,
                )?;
                draw_lucide_lines(s, sw, &[(16.0, 17.0, 7.0, 17.0), (17.0, 21.0, 9.0, 21.0)]);
            }
            WeatherKind::Drizzle => {
                // Exact Lucide `CloudDrizzle` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                draw_open_weather_cloud(
                    factory,
                    ctx,
                    cx,
                    cy,
                    s,
                    (4.0, 14.899),
                    (20.0, 16.242),
                    &b,
                    &stroke,
                    sw,
                )?;
                draw_lucide_lines(
                    s,
                    sw,
                    &[
                        (8.0, 14.0, 8.0, 15.5),
                        (8.0, 19.0, 8.0, 20.5),
                        (12.0, 16.0, 12.0, 17.5),
                        (12.0, 21.0, 12.0, 22.5),
                        (16.0, 14.0, 16.0, 15.5),
                        (16.0, 19.0, 16.0, 20.5),
                    ],
                );
            }
            WeatherKind::Rain => {
                // Exact Lucide `CloudRain` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                draw_open_weather_cloud(
                    factory,
                    ctx,
                    cx,
                    cy,
                    s,
                    (4.0, 14.899),
                    (20.0, 16.242),
                    &b,
                    &stroke,
                    sw,
                )?;
                draw_lucide_lines(
                    s,
                    sw,
                    &[
                        (8.0, 14.0, 8.0, 20.0),
                        (12.0, 16.0, 12.0, 22.0),
                        (16.0, 14.0, 16.0, 20.0),
                    ],
                );
            }
            WeatherKind::Snow => {
                // Exact Lucide `CloudSnow` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                draw_open_weather_cloud(
                    factory,
                    ctx,
                    cx,
                    cy,
                    s,
                    (4.0, 14.899),
                    (20.0, 16.242),
                    &b,
                    &stroke,
                    sw,
                )?;
                let dot_r = (1.0 * s).max(0.75);
                for (dx, dy) in [
                    (8.0f32, 15.0f32),
                    (8.0, 19.0),
                    (12.0, 17.0),
                    (12.0, 21.0),
                    (16.0, 15.0),
                    (16.0, 19.0),
                ] {
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: cx + (dx - 12.0) * s,
                                Y: cy + (dy - 12.0) * s,
                            },
                            radiusX: dot_r,
                            radiusY: dot_r,
                        },
                        &b,
                    );
                }
            }
            WeatherKind::Storm => {
                // Exact Lucide `CloudLightning` (size = 15.0)
                let s = 15.0 / 24.0;
                let sw = (2.1f32 * s).max(1.15);
                let pt = |x: f32, y: f32| Vector2 {
                    X: cx + (x - 12.0) * s,
                    Y: cy + (y - 12.0) * s,
                };
                draw_open_weather_cloud(
                    factory,
                    ctx,
                    cx,
                    cy,
                    s,
                    (6.0, 16.326),
                    (18.0, 16.973),
                    &b,
                    &stroke,
                    sw,
                )?;
                let bolt = factory.CreatePathGeometry()?;
                let sink = bolt.Open()?;
                sink.BeginFigure(pt(13.0, 12.0), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(pt(10.0, 17.0));
                sink.AddLine(pt(14.0, 17.0));
                sink.AddLine(pt(11.0, 22.0));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&bolt, &b, sw, &stroke);
            }
        }
    }
    Ok(())
}

pub fn draw_disk_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 5.2,
                    top: cy - 3.6,
                    right: cx + 5.2,
                    bottom: cy + 3.6,
                },
                radiusX: 1.4,
                radiusY: 1.4,
            },
            &b,
            1.15,
            None,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx - 4.8,
                Y: cy + 0.6,
            },
            Vector2 {
                X: cx + 4.8,
                Y: cy + 0.6,
            },
            &b,
            1.0,
            None,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 {
                    X: cx + 2.6,
                    Y: cy + 2.1,
                },
                radiusX: 0.75,
                radiusY: 0.75,
            },
            &b,
        );
    }
    Ok(())
}

pub fn draw_net_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        // Up arrow (left)
        let ux = cx - 2.3;
        ctx.DrawLine(
            Vector2 { X: ux, Y: cy + 4.4 },
            Vector2 { X: ux, Y: cy - 4.2 },
            &b,
            1.2,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: ux - 2.0,
                Y: cy - 2.2,
            },
            Vector2 { X: ux, Y: cy - 4.2 },
            &b,
            1.2,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: ux + 2.0,
                Y: cy - 2.2,
            },
            Vector2 { X: ux, Y: cy - 4.2 },
            &b,
            1.2,
            &stroke,
        );
        // Down arrow (right)
        let dx = cx + 2.3;
        ctx.DrawLine(
            Vector2 { X: dx, Y: cy - 4.2 },
            Vector2 { X: dx, Y: cy + 4.4 },
            &b,
            1.2,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: dx - 2.0,
                Y: cy + 2.4,
            },
            Vector2 { X: dx, Y: cy + 4.4 },
            &b,
            1.2,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: dx + 2.0,
                Y: cy + 2.4,
            },
            Vector2 { X: dx, Y: cy + 4.4 },
            &b,
            1.2,
            &stroke,
        );
    }
    Ok(())
}

pub fn draw_swap_arrows(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        let ty = cy - 2.0;
        ctx.DrawLine(
            Vector2 { X: cx - 4.0, Y: ty },
            Vector2 { X: cx + 4.0, Y: ty },
            &b,
            1.1,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx + 2.2,
                Y: ty - 1.8,
            },
            Vector2 { X: cx + 4.0, Y: ty },
            &b,
            1.1,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx + 2.2,
                Y: ty + 1.8,
            },
            Vector2 { X: cx + 4.0, Y: ty },
            &b,
            1.1,
            &stroke,
        );
        let by = cy + 2.0;
        ctx.DrawLine(
            Vector2 { X: cx - 4.0, Y: by },
            Vector2 { X: cx + 4.0, Y: by },
            &b,
            1.1,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx - 2.2,
                Y: by - 1.8,
            },
            Vector2 { X: cx - 4.0, Y: by },
            &b,
            1.1,
            &stroke,
        );
        ctx.DrawLine(
            Vector2 {
                X: cx - 2.2,
                Y: by + 1.8,
            },
            Vector2 { X: cx - 4.0, Y: by },
            &b,
            1.1,
            &stroke,
        );
    }
    Ok(())
}

pub fn draw_v_chevron(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    up: bool,
    size: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    let dir = if up { -1.0 } else { 1.0 };
    unsafe {
        let geom = factory.CreatePathGeometry()?;
        let sink = geom.Open()?;
        sink.BeginFigure(
            Vector2 {
                X: cx - size,
                Y: cy - dir * size * 0.45,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddLine(Vector2 {
            X: cx,
            Y: cy + dir * size * 0.45,
        });
        sink.AddLine(Vector2 {
            X: cx + size,
            Y: cy - dir * size * 0.45,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        ctx.DrawGeometry(&geom, &b, 1.3, &stroke);
    }
    Ok(())
}

pub fn draw_corners_icon(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    unsafe {
        ctx.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 6.0,
                    top: cy - 5.2,
                    right: cx + 6.0,
                    bottom: cy + 5.2,
                },
                radiusX: 3.2,
                radiusY: 3.2,
            },
            &b,
            1.35,
            None,
        );
    }
    Ok(())
}

pub fn draw_sliders_overlay_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    unsafe {
        // Left vertical bar (volume) + right vertical bar (brightness)
        for (dx, knob_y) in [(-3.0f32, -1.6f32), (3.0, 1.6)] {
            ctx.DrawLine(
                Vector2 {
                    X: cx + dx,
                    Y: cy - 5.6,
                },
                Vector2 {
                    X: cx + dx,
                    Y: cy + 5.6,
                },
                &b,
                1.35,
                &stroke,
            );
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 {
                        X: cx + dx,
                        Y: cy + knob_y,
                    },
                    radiusX: 1.9,
                    radiusY: 1.9,
                },
                &b,
            );
        }
    }
    Ok(())
}

pub fn draw_agent_icon(
    factory: &ID2D1Factory1,
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    kind: &crate::core::agents::AgentKind,
    color: D2D1_COLOR_F,
) -> Result<()> {
    use crate::core::agents::AgentKind;
    let b = brush(ctx, color)?;
    let stroke = round_stroke(factory)?;
    let r = size * 0.5;
    unsafe {
        match kind {
            AgentKind::Claude => {
                // Crisp 8-ray starburst mark
                for i in 0..8 {
                    let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let (s, c) = angle.sin_cos();
                    let inner = r * 0.22;
                    let outer = if i % 2 == 0 { r * 0.92 } else { r * 0.74 };
                    ctx.DrawLine(
                        Vector2 {
                            X: cx + c * inner,
                            Y: cy + s * inner,
                        },
                        Vector2 {
                            X: cx + c * outer,
                            Y: cy + s * outer,
                        },
                        &b,
                        (size * 0.12).max(1.25),
                        &stroke,
                    );
                }
            }
            AgentKind::Codex => {
                // Terminal prompt `>_`
                let geom = factory.CreatePathGeometry()?;
                let sink = geom.Open()?;
                sink.BeginFigure(
                    Vector2 {
                        X: cx - r * 0.65,
                        Y: cy - r * 0.48,
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                sink.AddLine(Vector2 {
                    X: cx - r * 0.05,
                    Y: cy,
                });
                sink.AddLine(Vector2 {
                    X: cx - r * 0.65,
                    Y: cy + r * 0.48,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&geom, &b, (size * 0.12).max(1.3), &stroke);
                ctx.DrawLine(
                    Vector2 {
                        X: cx + r * 0.08,
                        Y: cy + r * 0.48,
                    },
                    Vector2 {
                        X: cx + r * 0.72,
                        Y: cy + r * 0.48,
                    },
                    &b,
                    (size * 0.12).max(1.3),
                    &stroke,
                );
            }
            AgentKind::OpenCode => {
                // Angle brackets `<>`
                for dir in [-1.0f32, 1.0] {
                    let geom = factory.CreatePathGeometry()?;
                    let sink = geom.Open()?;
                    sink.BeginFigure(
                        Vector2 {
                            X: cx + dir * r * 0.28,
                            Y: cy - r * 0.50,
                        },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddLine(Vector2 {
                        X: cx + dir * r * 0.76,
                        Y: cy,
                    });
                    sink.AddLine(Vector2 {
                        X: cx + dir * r * 0.28,
                        Y: cy + r * 0.50,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    ctx.DrawGeometry(&geom, &b, (size * 0.12).max(1.3), &stroke);
                }
            }
            AgentKind::Antigravity | AgentKind::Custom(_) => {
                // Crisp 4-point sparkle star
                let geom = factory.CreatePathGeometry()?;
                let sink = geom.Open()?;
                let o = r * 0.94;
                let k = r * 0.22;
                sink.BeginFigure(Vector2 { X: cx, Y: cy - o }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(Vector2 {
                    X: cx + k,
                    Y: cy - k,
                });
                sink.AddLine(Vector2 { X: cx + o, Y: cy });
                sink.AddLine(Vector2 {
                    X: cx + k,
                    Y: cy + k,
                });
                sink.AddLine(Vector2 { X: cx, Y: cy + o });
                sink.AddLine(Vector2 {
                    X: cx - k,
                    Y: cy + k,
                });
                sink.AddLine(Vector2 { X: cx - o, Y: cy });
                sink.AddLine(Vector2 {
                    X: cx - k,
                    Y: cy - k,
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                ctx.FillGeometry(&geom, &b, None);
            }
        }
    }
    Ok(())
}
