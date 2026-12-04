//! Layout-owned input regions. Rendering, pointer selection and directional
//! focus share these logical-pixel rectangles; no entity IDs are involved.
#[derive(Clone, Debug)]
pub(crate) struct Control<A> {
    pub rect: [f32; 4],
    pub action: A,
}

impl<A> Control<A> {
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let [x, y, w, h] = self.rect;
        p[0] >= x && p[0] < x + w && p[1] >= y && p[1] < y + h
    }

    fn center(&self) -> [f32; 2] {
        [
            self.rect[0] + self.rect[2] * 0.5,
            self.rect[1] + self.rect[3] * 0.5,
        ]
    }
}

pub(crate) fn hit<A>(controls: &[Control<A>], point: [f32; 2]) -> Option<usize> {
    controls.iter().rposition(|control| control.contains(point))
}

pub(crate) fn directional<A>(
    controls: &[Control<A>],
    selected: usize,
    direction: [f32; 2],
) -> Option<usize> {
    let center = controls.get(selected)?.center();
    controls
        .iter()
        .enumerate()
        .filter_map(|(i, control)| {
            let p = control.center();
            let d = [p[0] - center[0], p[1] - center[1]];
            let forward = d[0] * direction[0] + d[1] * direction[1];
            let side = d[0] * direction[1] - d[1] * direction[0];
            (forward > 1.).then_some((i, forward + side.abs() * 3.))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_and_focus_use_identical_rectangles() {
        let boxes = [
            Control {
                rect: [0., 0., 10., 10.],
                action: 0,
            },
            Control {
                rect: [20., 0., 10., 10.],
                action: 1,
            },
            Control {
                rect: [0., 20., 10., 10.],
                action: 2,
            },
        ];
        assert_eq!(hit(&boxes, [21., 5.]), Some(1));
        assert_eq!(hit(&boxes, [10., 5.]), None);
        assert_eq!(directional(&boxes, 0, [1., 0.]), Some(1));
        assert_eq!(directional(&boxes, 0, [0., 1.]), Some(2));
        assert_eq!(directional(&boxes, 0, [-1., 0.]), None);
        assert_eq!(boxes[1].action, 1);
    }
}
