// origem: Parallel icons/escolhidos · mi:close, mi:remove, mi:chevron-right,
// keyline-icons:arrow-right-left e iconaut:desktop, em coordenadas de 24 unidades.
use super::d2d::{UiRect, stroke_rounded_rect};
use windows::Win32::Graphics::Direct2D::{
    Common::D2D1_COLOR_F, D2D1_ELLIPSE, ID2D1HwndRenderTarget,
};
use windows_numerics::Vector2;

pub enum Icon {
    Close,
    Minus,
    Next,
    Swap,
    Monitor,
}

impl Icon {
    pub fn draw(&self, rt: &ID2D1HwndRenderTarget, rect: UiRect, size: f32, color: D2D1_COLOR_F) {
        let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&color, None) }) else {
            return;
        };
        let s = size / 24.0;
        let x = rect.x + (rect.w - size) / 2.0;
        let y = rect.y + (rect.h - size) / 2.0;
        let width = if matches!(self, Self::Monitor) {
            1.75
        } else {
            2.0
        } * s;
        let line = |x1, y1, x2, y2| {
            let at = |u: f32, v: f32| Vector2 {
                X: x + u * s,
                Y: y + v * s,
            };
            let a = at(x1, y1);
            let b = at(x2, y2);
            unsafe {
                rt.DrawLine(a, b, &brush, width, None);
                for point in [a, b] {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point,
                            radiusX: width / 2.0,
                            radiusY: width / 2.0,
                        },
                        &brush,
                    );
                }
            }
        };
        match self {
            Self::Close => {
                line(6., 6., 18., 18.);
                line(6., 18., 18., 6.);
            }
            Self::Minus => line(5., 12., 19., 12.),
            Self::Next => {
                line(10., 6., 16., 12.);
                line(16., 12., 10., 18.);
            }
            Self::Swap => {
                line(3., 7., 21., 7.);
                line(17., 3., 21., 7.);
                line(21., 7., 17., 11.);
                line(21., 17., 3., 17.);
                line(7., 21., 3., 17.);
                line(3., 17., 7., 13.);
            }
            Self::Monitor => {
                stroke_rounded_rect(
                    rt,
                    UiRect::new(x + 2.28 * s, y + 3.36 * s, 19.44 * s, 13.5 * s),
                    2. * s,
                    width,
                    color,
                );
                line(12., 16.86, 12., 20.64);
                line(7.68, 20.64, 16.32, 20.64);
            }
        }
    }
}
