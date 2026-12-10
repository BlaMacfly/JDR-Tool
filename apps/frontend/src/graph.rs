//! Disposition d'un graphe par forces (Fruchterman et Reingold) : les nœuds
//! se repoussent, les arêtes les rapprochent selon leur poids. Déterministe :
//! les mêmes données donnent toujours le même dessin.

/// Une arête entre les nœuds `a` et `b` ; `weight` règle l'attraction (1 :
/// alliés serrés, proche de 0 : ennemis à distance).
#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub a: usize,
    pub b: usize,
    pub weight: f64,
}

/// Positions des `count` nœuds dans un cadre `width` × `height`, à
/// `margin` des bords.
pub fn layout(
    count: usize,
    edges: &[Edge],
    width: f64,
    height: f64,
    margin: f64,
) -> Vec<(f64, f64)> {
    let (cx, cy) = (width / 2.0, height / 2.0);
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![(cx, cy)];
    }
    let inner_w = (width - 2.0 * margin).max(1.0);
    let inner_h = (height - 2.0 * margin).max(1.0);
    // Départ en cercle (légèrement en spirale pour ne pas être symétrique).
    let radius = inner_w.min(inner_h) / 2.0;
    let mut pos: Vec<(f64, f64)> = (0..count)
        .map(|i| {
            let angle = i as f64 / count as f64 * std::f64::consts::TAU;
            let r = radius * (0.75 + 0.25 * ((i % 3) as f64 / 2.0));
            (cx + r * angle.cos(), cy + r * angle.sin())
        })
        .collect();
    let k = (inner_w * inner_h / count as f64).sqrt() * 0.75;
    let iterations = 300;
    let mut temperature = inner_w.min(inner_h) / 8.0;
    let cooling = temperature / iterations as f64;
    let mut shift = vec![(0.0f64, 0.0f64); count];
    for _ in 0..iterations {
        shift.iter_mut().for_each(|s| *s = (0.0, 0.0));
        for i in 0..count {
            for j in (i + 1)..count {
                let (dx, dy) = (pos[i].0 - pos[j].0, pos[i].1 - pos[j].1);
                let distance = (dx * dx + dy * dy).sqrt().max(0.01);
                let force = k * k / distance;
                let (ux, uy) = (dx / distance, dy / distance);
                shift[i].0 += ux * force;
                shift[i].1 += uy * force;
                shift[j].0 -= ux * force;
                shift[j].1 -= uy * force;
            }
        }
        for edge in edges {
            if edge.a == edge.b || edge.a >= count || edge.b >= count {
                continue;
            }
            let (dx, dy) = (pos[edge.a].0 - pos[edge.b].0, pos[edge.a].1 - pos[edge.b].1);
            let distance = (dx * dx + dy * dy).sqrt().max(0.01);
            let force = distance * distance / k * edge.weight;
            let (ux, uy) = (dx / distance, dy / distance);
            shift[edge.a].0 -= ux * force;
            shift[edge.a].1 -= uy * force;
            shift[edge.b].0 += ux * force;
            shift[edge.b].1 += uy * force;
        }
        // Une légère gravité garde les composantes isolées dans le cadre.
        for (i, p) in pos.iter().enumerate() {
            shift[i].0 += (cx - p.0) * 0.02 * k / 10.0;
            shift[i].1 += (cy - p.1) * 0.02 * k / 10.0;
        }
        for (p, s) in pos.iter_mut().zip(&shift) {
            let length = (s.0 * s.0 + s.1 * s.1).sqrt().max(0.01);
            let step = length.min(temperature);
            p.0 = (p.0 + s.0 / length * step).clamp(margin, width - margin);
            p.1 = (p.1 + s.1 / length * step).clamp(margin, height - margin);
        }
        temperature = (temperature - cooling).max(0.5);
    }
    pos
}
