struct SpatialGrid {
    points: Vec<(i64, i64)>,
    columns: i64,
    rows: i64,
    size: i64,
    first: Vec<i64>,
    next: Vec<i64>,
}

fn spatial_grid(points: Vec<(i64, i64)>, width: i64, height: i64, size: i64) -> SpatialGrid {
    if width <= 0 || height <= 0 || width > 0x7fffffff || height > 0x7fffffff || size <= 0 {
        return SpatialGrid {
            points: vec![],
            columns: 0,
            rows: 0,
            size: 1,
            first: vec![],
            next: vec![],
        };
    }
    let columns = 1 + (width - 1) / size;
    let rows = 1 + (height - 1) / size;
    let mut first = vec![-1; (columns * rows) as usize];
    let mut next = vec![-2; points.len()];
    for (i, &(x, y)) in points.iter().enumerate().rev() {
        if x < 0 || y < 0 || x >= width || y >= height {
            continue;
        }
        let cell = (y / size * columns + x / size) as usize;
        next[i] = first[cell];
        first[cell] = i as i64;
    }
    SpatialGrid {
        points,
        columns,
        rows,
        size,
        first,
        next,
    }
}

fn for_neighbors(grid: &SpatialGrid, i: usize, radius: i64, mut visit: impl FnMut(usize)) {
    if i >= grid.next.len() || grid.next[i] == -2 || radius < 0 {
        return;
    }
    let (px, py) = grid.points[i];
    let r = radius.min(3037000499);
    let left = (px - r).max(0) / grid.size;
    let top = (py - r).max(0) / grid.size;
    let right = (grid.columns - 1).min((px + r) / grid.size);
    let bottom = (grid.rows - 1).min((py + r) / grid.size);
    let squared = r * r;
    for y in top..=bottom {
        let row = y * grid.columns;
        for cell in row + left..=row + right {
            let mut j = grid.first[cell as usize];
            while j >= 0 {
                if j as usize != i {
                    let (qx, qy) = grid.points[j as usize];
                    let dx = qx - px;
                    let dy = qy - py;
                    if dx * dx + dy * dy <= squared {
                        visit(j as usize);
                    }
                }
                j = grid.next[j as usize];
            }
        }
    }
}

pub fn nearby(seed: i64) -> i64 {
    let mut state = seed as u32;
    let mut points = Vec::new();
    for _ in 0..256 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        points.push((i64::from(state >> 24), i64::from((state >> 16) & 255)));
    }
    let grid = spatial_grid(points, 256, 256, 16);
    let mut result = 0u32;
    for i in 0..grid.points.len() {
        for_neighbors(&grid, i, 12, |j| {
            result = result.wrapping_mul(31).wrapping_add((i * 256 + j) as u32);
        });
    }
    i64::from(result)
}
