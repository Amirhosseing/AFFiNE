use std::{borrow::Cow, collections::BTreeMap, rc::Rc};

use crate::edgeless::LiveGeomOverride;
use blocksuite_playground_doc::read::{
    ConnectorEndpoint, ConnectorMode, ShapeType, SurfaceConnector, SurfaceElement,
    SurfaceElementKind,
};
use ui::{ScaledPixels, TransformationMatrix, point};

use super::{P, WorldBounds, paint::Item};

pub(super) struct CachedItem {
    pub item: Rc<Item>,
    reference: Rc<Geometry>,
    translation: P,
}

struct Geometry {
    item: Rc<Item>,
    kind: SurfaceElementKind,
    seed: i32,
    region: WorldBounds,
    endpoints: Option<[Endpoint; 2]>,
}

impl CachedItem {
    pub fn new(
        item: Rc<Item>,
        element: &SurfaceElement,
        region: WorldBounds,
        endpoints: Option<[Endpoint; 2]>,
    ) -> Self {
        Self {
            item: Rc::clone(&item),
            reference: Rc::new(Geometry {
                item,
                kind: element.kind.clone(),
                seed: element.seed,
                region,
                endpoints,
            }),
            translation: P::default(),
        }
    }

    pub fn element(&self, element: &SurfaceElement, region: WorldBounds) -> Option<P> {
        if self.reference.seed != element.seed
            || matches!(element.kind, SurfaceElementKind::Mindmap(_))
        {
            return None;
        }
        let delta = translation(self.reference.region, region)?;
        if region.rotate != 0. && delta != P::default() {
            return None;
        }
        if self.reference.kind == element.kind {
            return Some(delta);
        }
        if delta == P::default() {
            return None;
        }
        let mut kind = element.kind.clone();
        match (&self.reference.kind, &mut kind) {
            (SurfaceElementKind::Shape(old), SurfaceElementKind::Shape(new)) => {
                new.xywh = old.xywh;
            }
            (SurfaceElementKind::Text(old), SurfaceElementKind::Text(new)) => {
                new.xywh = old.xywh;
            }
            (SurfaceElementKind::Brush(old), SurfaceElementKind::Brush(new))
            | (SurfaceElementKind::Highlighter(old), SurfaceElementKind::Highlighter(new)) => {
                new.xywh = old.xywh;
            }
            _ => return None,
        }
        (self.reference.kind == kind).then_some(delta)
    }

    pub fn connector(
        &self,
        connector: &SurfaceConnector,
        seed: i32,
        endpoints: [Endpoint; 2],
    ) -> Option<(P, WorldBounds)> {
        let SurfaceElementKind::Connector(old) = &self.reference.kind else {
            return None;
        };
        if seed != self.reference.seed {
            return None;
        }
        let [old_a, old_b] = self.reference.endpoints?;
        let [a, b] = endpoints;
        let delta = old_a.translation_to(a)?;
        if old_b.translation_to(b)? != delta {
            return None;
        }
        if connector != old {
            if delta == P::default() {
                return None;
            }
            let mut translated = connector.clone();
            for (endpoint, previous) in [
                (&mut translated.source, &old.source),
                (&mut translated.target, &old.target),
            ] {
                if endpoint.id.is_none() && previous.id.is_none() {
                    endpoint.position = previous.position;
                }
            }
            // Rendering uses the route for the label origin and only reads its stored size.
            if let (Some([x, y, ..]), Some([_, _, w, h])) = (old.label_xywh, connector.label_xywh) {
                translated.label_xywh = Some([x, y, w, h]);
            }
            if translated != *old {
                return None;
            }
        }
        if connector.mode == ConnectorMode::Orthogonal
            && delta != P::default()
            && (!(a.on_integer_grid(&connector.source)
                && b.on_integer_grid(&connector.target)
                && old_a.on_integer_grid(&old.source)
                && old_b.on_integer_grid(&old.target))
                || delta.0.fract() != 0.
                || delta.1.fract() != 0.)
        {
            // Orthogonal routing rounds world coordinates when it builds the graph.
            return None;
        }
        let mut region = self.reference.region;
        region.xywh[0] += delta.0;
        region.xywh[1] += delta.1;
        Some((delta, region))
    }

    pub fn placed(self: &Rc<Self>, delta: P, region: WorldBounds) -> Rc<Self> {
        if delta == self.translation {
            return Rc::clone(self);
        }
        let mut item = (*self.reference.item).clone();
        let offset = TransformationMatrix::unit().translate(point(
            ScaledPixels(delta.0 as f32),
            ScaledPixels(delta.1 as f32),
        ));
        item.path_transform = offset.compose(item.path_transform);
        if let Some(label) = &mut item.label {
            label.origin = label.origin.add(delta);
            if let Some((pill, _)) = &mut label.pill {
                translate_bounds(pill, delta);
            }
        }
        if let Some(clip) = &mut item.label_clip {
            translate_bounds(clip, delta);
        }
        item.bounds.origin += delta.ui();
        item.local_xywh = region.xywh;
        for (x, y) in &mut item.polyline {
            *x = (f64::from(*x) + delta.0) as f32;
            *y = (f64::from(*y) + delta.1) as f32;
        }
        Rc::new(Self {
            item: Rc::new(item),
            reference: Rc::clone(&self.reference),
            translation: delta,
        })
    }
}

fn translate_bounds(bounds: &mut WorldBounds, delta: P) {
    bounds.xywh[0] += delta.0;
    bounds.xywh[1] += delta.1;
}

fn translation(old: WorldBounds, new: WorldBounds) -> Option<P> {
    (old.rotate == new.rotate && old.xywh[2..] == new.xywh[2..])
        .then(|| P(new.xywh[0] - old.xywh[0], new.xywh[1] - old.xywh[1]))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Endpoint {
    Bound(WorldBounds, ShapeType),
    Free([f64; 2]),
    Missing,
}

impl Endpoint {
    pub fn resolve(
        endpoint: &ConnectorEndpoint,
        bounds: &BTreeMap<String, WorldBounds>,
        shapes: &BTreeMap<&str, ShapeType>,
    ) -> Self {
        match endpoint.id.as_deref() {
            Some(id) => bounds.get(id).map_or(Self::Missing, |b| {
                Self::Bound(*b, shapes.get(id).copied().unwrap_or(ShapeType::Rect))
            }),
            None => endpoint.position.map_or(Self::Missing, Self::Free),
        }
    }

    fn translation_to(self, new: Self) -> Option<P> {
        match (self, new) {
            (Self::Bound(old, a), Self::Bound(new, b)) if a == b => translation(old, new),
            (Self::Free([x, y]), Self::Free([u, v])) => Some(P(u - x, v - y)),
            _ => None,
        }
    }

    fn on_integer_grid(self, endpoint: &ConnectorEndpoint) -> bool {
        let is_grid = |x: f64| x.fract() == 0. && x.abs() <= 1_048_576.;
        match self {
            Self::Bound(b, ShapeType::Rect) => {
                b.rotate == 0.
                    && b.xywh.into_iter().all(is_grid)
                    && endpoint
                        .position
                        .is_none_or(|p| matches!(p, [0.5, 0.] | [0.5, 1.] | [0., 0.5] | [1., 0.5]))
            }
            Self::Free(p) => p.into_iter().all(is_grid),
            _ => false,
        }
    }
}

pub(super) fn world_override(current: WorldBounds, geom: &LiveGeomOverride) -> WorldBounds {
    let r = geom.rect;
    WorldBounds {
        xywh: [r.x, r.y, r.w, r.h].map(f64::from),
        rotate: geom.rotate_deg.map_or(current.rotate, f64::from),
    }
}

pub(super) fn patch_connector<'a>(
    connector: &'a SurfaceConnector,
    geom: &LiveGeomOverride,
) -> Cow<'a, SurfaceConnector> {
    let (dx, dy) = geom.delta;
    if (dx, dy) == (0., 0.)
        || [&connector.source, &connector.target]
            .into_iter()
            .all(|e| e.id.is_some())
    {
        return Cow::Borrowed(connector);
    }
    let mut connector = connector.clone();
    for endpoint in [&mut connector.source, &mut connector.target] {
        if endpoint.id.is_none()
            && let Some([x, y]) = endpoint.position
        {
            endpoint.position = Some([x + f64::from(dx), y + f64::from(dy)]);
        }
    }
    Cow::Owned(connector)
}

pub(super) fn patch_element(
    element: &SurfaceElement,
    geom: Option<&LiveGeomOverride>,
) -> SurfaceElement {
    let mut kind = element.kind.clone();
    let mut rotate = element.rotate;
    if let Some(geom) = geom {
        let world = world_override(
            WorldBounds {
                xywh: [0.; 4],
                rotate,
            },
            geom,
        );
        rotate = world.rotate;
        let xywh = world.xywh;
        match &mut kind {
            SurfaceElementKind::Shape(s) => s.xywh = xywh,
            SurfaceElementKind::Text(t) => t.xywh = xywh,
            SurfaceElementKind::Brush(b) | SurfaceElementKind::Highlighter(b) => b.xywh = xywh,
            SurfaceElementKind::Connector(c) => {
                if let Cow::Owned(patched) = patch_connector(c, geom) {
                    *c = patched;
                }
            }
            _ => {}
        }
    }
    SurfaceElement {
        id: element.id.clone(),
        index: element.index.clone(),
        hidden: element.hidden,
        locked_by_self: element.locked_by_self,
        seed: element.seed,
        rotate,
        props: BTreeMap::new(),
        kind,
    }
}
