//! 3D models: STL, OBJ, PLY, OFF, 3MF and GLB, drawn by the CPU and turned with the mouse.
use crate::{data::Json, docs, image::Img};

type P = [f32; 3];
#[derive(Clone)]
pub struct Mesh {
    pub faces: Vec<[P; 3]>,
}
const MAX_FACES: usize = 3_000_000;

pub fn load(ext: &str, d: &[u8]) -> Option<Mesh> {
    let mut faces = match ext {
        "stl" => stl(d),
        "obj" => obj(&String::from_utf8_lossy(d)),
        "off" => off(&String::from_utf8_lossy(d)),
        "ply" => ply(d),
        "3mf" => three_mf(d),
        "glb" => glb(d),
        _ => None,
    }?;
    faces.retain(|f| f.iter().flatten().all(|c| c.is_finite()));
    // STL, PLY and 3MF put the vertical axis in Z, the others in Y
    if !matches!(ext, "stl" | "ply" | "3mf") {
        faces.iter_mut().flatten().for_each(|p| *p = [p[0], -p[2], p[1]])
    }
    let (mut a, mut b) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in faces.iter().flatten() {
        for k in 0..3 {
            a[k] = a[k].min(p[k]);
            b[k] = b[k].max(p[k])
        }
    }
    let r = (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f32>().sqrt() / 2.;
    if faces.is_empty() || r <= 0. {
        return None;
    }
    faces.iter_mut().flatten().for_each(|p| *p = std::array::from_fn(|k| (p[k] - (a[k] + b[k]) / 2.) / r));
    Some(Mesh { faces })
}

fn f32_at(d: &[u8], i: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?))
}
fn u32_at(d: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn point(d: &[u8], i: usize) -> Option<P> {
    Some([f32_at(d, i)?, f32_at(d, i + 4)?, f32_at(d, i + 8)?])
}
fn stl(d: &[u8]) -> Option<Vec<[P; 3]>> {
    let n = u32_at(d, 80).unwrap_or(0);
    if n > 0 && d.len() >= 84 + n * 50 {
        return (0..n.min(MAX_FACES)).map(|k| Some([point(d, 96 + k * 50)?, point(d, 108 + k * 50)?, point(d, 120 + k * 50)?])).collect();
    }
    let t = std::str::from_utf8(d).ok()?;
    let v: Vec<P> = t.lines().filter_map(|l| numbers(l.trim().strip_prefix("vertex")?)).collect();
    Some(v.chunks_exact(3).take(MAX_FACES).map(|c| [c[0], c[1], c[2]]).collect())
}
fn numbers(s: &str) -> Option<P> {
    let mut i = s.split_whitespace().map(|x| x.parse().ok());
    Some([i.next()??, i.next()??, i.next()??])
}
/// Splits a polygon into triangles that share its first corner.
fn fan(out: &mut Vec<[P; 3]>, v: &[P], k: &[usize]) {
    for c in k.windows(2).skip(1) {
        if let (Some(a), Some(b), Some(c), true) = (v.get(k[0]), v.get(c[0]), v.get(c[1]), out.len() < MAX_FACES) {
            out.push([*a, *b, *c])
        }
    }
}
fn obj(t: &str) -> Option<Vec<[P; 3]>> {
    let (mut v, mut o) = (vec![], vec![]);
    for l in t.lines() {
        if let Some(p) = l.strip_prefix("v ") {
            v.push(numbers(p)?)
        } else if let Some(f) = l.strip_prefix("f ") {
            let k: Vec<usize> = f
                .split_whitespace()
                .filter_map(|x| x.split('/').next()?.parse::<i64>().ok())
                .map(|n| if n < 0 { v.len() as i64 + n } else { n - 1 } as usize)
                .collect();
            fan(&mut o, &v, &k)
        }
    }
    Some(o)
}
fn off(t: &str) -> Option<Vec<[P; 3]>> {
    let t: String = t.lines().map(|l| l.split('#').next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    let t = t.trim_start();
    let mut w = t[t.find("OFF")? + 3..].split_whitespace().map(|x| x.parse::<f32>().unwrap_or(0.));
    let (nv, nf) = (w.next()? as usize, w.next()? as usize);
    w.next()?;
    let mut v = vec![];
    for _ in 0..nv {
        v.push([w.next()?, w.next()?, w.next()?])
    }
    let mut o = vec![];
    let body: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    for l in body.iter().rev().take(nf).rev() {
        let k: Vec<usize> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        fan(&mut o, &v, k.get(1..=*k.first()?)?)
    }
    Some(o)
}
fn ply(d: &[u8]) -> Option<Vec<[P; 3]>> {
    let end = d.windows(10).position(|x| x == b"end_header")?;
    let head = std::str::from_utf8(&d[..end]).ok()?;
    let mut i = end + d[end..].iter().position(|c| *c == b'\n')? + 1;
    let size = |t: &str| match t {
        "char" | "uchar" | "int8" | "uint8" => 1,
        "short" | "ushort" | "int16" | "uint16" => 2,
        "double" | "float64" => 8,
        _ => 4,
    };
    // Each element: name, count and its properties as (name, list size type, type)
    let mut elements: Vec<(&str, usize, Vec<(&str, &str, &str)>)> = vec![];
    for l in head.lines() {
        match l.split_whitespace().collect::<Vec<_>>()[..] {
            ["element", n, c] => elements.push((n, c.parse().ok()?, vec![])),
            ["property", "list", c, t, n] => elements.last_mut()?.2.push((n, c, t)),
            ["property", t, n] => elements.last_mut()?.2.push((n, "", t)),
            _ => {}
        }
    }
    let ascii = head.contains("format ascii");
    let big = head.contains("big_endian");
    let mut words = ascii.then(|| std::str::from_utf8(&d[i..]).ok().map(|t| t.split_ascii_whitespace())).flatten();
    let mut read = |t: &str| -> Option<f64> {
        if ascii {
            return words.as_mut()?.next()?.parse().ok();
        }
        let n = size(t);
        let mut b: Vec<u8> = d.get(i..i + n)?.to_vec();
        i += n;
        if big {
            b.reverse()
        }
        Some(match t {
            "float" | "float32" => f32::from_le_bytes(b.try_into().ok()?) as f64,
            "double" | "float64" => f64::from_le_bytes(b.try_into().ok()?),
            _ => b.iter().rev().fold(0u64, |a, c| a << 8 | *c as u64) as f64,
        })
    };
    let (mut v, mut o) = (vec![], vec![]);
    for (name, count, props) in elements {
        for _ in 0..count {
            let mut p = [0f32; 3];
            for (n, list, t) in &props {
                if list.is_empty() {
                    let x = read(t)? as f32;
                    if let Some(k) = ["x", "y", "z"].iter().position(|c| c == n) {
                        p[k] = x
                    }
                } else {
                    let c = read(list)? as usize;
                    let k: Option<Vec<usize>> = (0..c.min(100_000)).map(|_| read(t).map(|x| x as usize)).collect();
                    if n.starts_with("vert") {
                        fan(&mut o, &v, &k?)
                    }
                }
            }
            if name == "vertex" {
                v.push(p)
            }
        }
    }
    Some(o)
}
fn three_mf(d: &[u8]) -> Option<Vec<[P; 3]>> {
    let x = docs::entry(d, "3D/3dmodel.model")?;
    let (mut v, mut o) = (vec![], vec![]);
    docs::tags(&x, |t, _| {
        let n = |k: &str| docs::attr(t, k).and_then(|x| x.parse::<f32>().ok());
        if t.starts_with("mesh") {
            v.clear()
        } else if t.starts_with("vertex ") {
            v.push([n("x").unwrap_or(0.), n("y").unwrap_or(0.), n("z").unwrap_or(0.)])
        } else if t.starts_with("triangle ") {
            if let (Some(a), Some(b), Some(c)) = (n("v1"), n("v2"), n("v3")) {
                fan(&mut o, &v, &[a as usize, b as usize, c as usize])
            }
        }
    });
    Some(o)
}

type M = [f32; 16];
fn mul(a: &M, b: &M) -> M {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}
fn glb(d: &[u8]) -> Option<Vec<[P; 3]>> {
    if !d.starts_with(b"glTF") {
        return None;
    }
    let n = u32_at(d, 12)?;
    let j = Json::parse(std::str::from_utf8(d.get(20..20 + n)?).ok()?)?;
    let bin = d.get(28 + n..)?;
    let accessor = |k: usize| -> Option<(usize, usize, usize, usize)> {
        let a = j.get("accessors")?.at(k)?;
        let view = j.get("bufferViews")?.at(a.get("bufferView")?.num()? as usize)?;
        let z = |j: &Json, k: &str| j.get(k).and_then(|x| x.num()).unwrap_or(0.) as usize;
        Some((z(view, "byteOffset") + z(a, "byteOffset"), z(a, "count"), z(a, "componentType"), z(view, "byteStride")))
    };
    let mut o = vec![];
    const ONE: M = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
    let nodes = j.get("nodes")?;
    let list = |j: Option<&Json>| -> Vec<usize> { j.map(|x| x.items().iter().filter_map(|x| x.num().map(|n| n as usize)).collect()).unwrap_or_default() };
    let children: std::collections::HashSet<usize> = nodes.items().iter().flat_map(|n| list(n.get("children"))).collect();
    let mut stack: Vec<(usize, M, u32)> = (0..nodes.items().len()).filter(|k| !children.contains(k)).map(|k| (k, ONE, 0)).collect();
    while let Some((k, parent, depth)) = stack.pop() {
        let Some(node) = nodes.at(k).filter(|_| depth < 64) else { continue };
        let v = |n: &str, d: Vec<f32>| {
            node.get(n).map(|x| x.items().iter().filter_map(|x| x.num().map(|x| x as f32)).collect::<Vec<_>>()).filter(|v| v.len() == d.len()).unwrap_or(d)
        };
        let (t, r, s) = (v("translation", vec![0.; 3]), v("rotation", vec![0., 0., 0., 1.]), v("scale", vec![1.; 3]));
        let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
        let turn = [
            1. - 2. * (y * y + z * z),
            2. * (x * y + z * w),
            2. * (x * z - y * w),
            2. * (x * y - z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z + x * w),
            2. * (x * z + y * w),
            2. * (y * z - x * w),
            1. - 2. * (x * x + y * y),
        ];
        let mut local = ONE;
        for c in 0..3 {
            for r in 0..3 {
                local[c * 4 + r] = turn[c * 3 + r] * s[c]
            }
            local[12 + c] = t[c]
        }
        let own = v("matrix", local.to_vec());
        let m = mul(&parent, &own.try_into().ok()?);
        stack.extend(list(node.get("children")).into_iter().map(|c| (c, m, depth + 1)));
        let Some(mesh) = node.get("mesh").and_then(|x| x.num()) else { continue };
        for p in j.get("meshes")?.at(mesh as usize)?.get("primitives")?.items() {
            if p.get("mode").and_then(|x| x.num()).unwrap_or(4.) != 4. {
                continue;
            }
            let Some((a, n, _, stride)) = p.get("attributes").and_then(|x| x.get("POSITION")).and_then(|x| x.num()).and_then(|x| accessor(x as usize)) else {
                continue;
            };
            let stride = if stride == 0 { 12 } else { stride };
            let v: Vec<P> = (0..n)
                .map_while(|k| point(bin, a + k * stride))
                .map(|p| std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]))
                .collect();
            let k: Vec<usize> = match p.get("indices").and_then(|x| x.num()).and_then(|x| accessor(x as usize)) {
                Some((a, n, kind, _)) => (0..n)
                    .map_while(|k| match kind {
                        5121 => bin.get(a + k).map(|x| *x as usize),
                        5123 => bin.get(a + k * 2..a + k * 2 + 2).map(|x| x[0] as usize | (x[1] as usize) << 8),
                        _ => u32_at(bin, a + k * 4),
                    })
                    .collect(),
                None => (0..v.len()).collect(),
            };
            k.chunks_exact(3).for_each(|k| fan(&mut o, &v, k))
        }
    }
    Some(o)
}

impl Mesh {
    /// Draws the model turned `yaw` and `tilt` radians, with a soft light that comes from the viewer.
    pub fn draw(&self, w: u32, h: u32, yaw: f32, tilt: f32, zoom: f32) -> Img {
        let (wi, hi) = (w as i32, h as i32);
        let mut v = vec![0u8; (w * h * 4) as usize];
        let mut depth = vec![f32::MIN; (w * h) as usize];
        let ((sy, cy), (st, ct)) = (yaw.sin_cos(), tilt.sin_cos());
        let k = w.min(h) as f32 * 0.47 * zoom;
        let place = |p: &P| {
            let (x, y) = (p[0] * cy - p[1] * sy, p[0] * sy + p[1] * cy);
            [w as f32 / 2. + x * k, h as f32 / 2. - (p[2] * ct + y * st) * k, p[2] * st - y * ct]
        };
        for f in &self.faces {
            let [a, b, c] = [place(&f[0]), place(&f[1]), place(&f[2])];
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let (nx, ny) =
                ((b[1] - a[1]) * (c[2] - a[2]) * k - (b[2] - a[2]) * k * (c[1] - a[1]), (b[2] - a[2]) * k * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) * k);
            let n = (nx * nx + ny * ny + area * area).sqrt();
            let s = area.signum();
            let light = 0.28 + 0.6 * area.abs() / n + 0.14 * ((nx - ny) * s / n).max(0.);
            let rgb = [235f32, 178., 150.].map(|c| (c * light).min(255.) as u8);
            let range = |k: usize, m: i32| {
                let (p, q) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
                (p.floor() as i32).clamp(0, m)..(q.ceil() as i32 + 1).clamp(0, m)
            };
            for y in range(1, hi) {
                for x in range(0, wi) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let e = |p: &P, q: &P| ((q[0] - p[0]) * (py - p[1]) - (q[1] - p[1]) * (px - p[0])) / area;
                    let (u, t, r) = (e(&b, &c), e(&c, &a), e(&a, &b));
                    if u < 0. || t < 0. || r < 0. {
                        continue;
                    }
                    let z = u * a[2] + t * b[2] + r * c[2];
                    let o = (y * wi + x) as usize;
                    if z > depth[o] {
                        depth[o] = z;
                        v[o * 4..o * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255])
                    }
                }
            }
        }
        Img { w, h, v }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SQUARE: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1/1 2/2 3/3 4/4\n";
    #[test]
    fn readers() {
        assert_eq!(load("obj", SQUARE.as_bytes()).unwrap().faces.len(), 2);
        assert_eq!(load("obj", SQUARE.replace("1/1 2/2 3/3 4/4", "-4 -3 -2").as_bytes()).unwrap().faces.len(), 1);
        assert_eq!(load("off", b"OFF\n4 1 0\n0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3\n").unwrap().faces.len(), 2);
        let head = |f: &str| {
            format!("ply\nformat {f} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n")
        };
        assert_eq!(load("ply", (head("ascii") + "0 0 0\n1 0 0\n1 1 0\n3 0 1 2\n").as_bytes()).unwrap().faces.len(), 1);
        let mut b = head("binary_little_endian").into_bytes();
        [0f32, 0., 0., 1., 0., 0., 1., 1., 0.].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.push(3);
        [0u32, 1, 2].iter().for_each(|x| b.extend(x.to_le_bytes()));
        assert_eq!(load("ply", &b).unwrap().faces.len(), 1);
        assert_eq!(load("stl", b"solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n").unwrap().faces.len(), 1);
        assert!(load("stl", b"solid").is_none() && load("glb", b"glTF").is_none());
    }
    #[test]
    fn draws() {
        let m = load("obj", SQUARE.as_bytes()).unwrap();
        let i = m.draw(64, 64, 0., 0., 1.);
        assert_eq!((i.v[(32 * 64 + 32) * 4 + 3], i.v[3]), (255, 0));
    }
}
