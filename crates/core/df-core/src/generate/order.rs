//! Creation order of objects that depend on each other.

/// An order of `0..dependencies.len()` in which each item comes after the ones it
/// depends on, keeping the given order where it is free to. In a cycle one member has to
/// go first: its dependencies are then not all met.
pub fn dependency_order(dependencies: &[Vec<usize>]) -> Vec<usize> {
    let mut placed = vec![false; dependencies.len()];
    let mut order = Vec::with_capacity(dependencies.len());
    let unmet = |item: usize, placed: &[bool]| {
        dependencies[item]
            .iter()
            .copied()
            .find(|&other| other != item && !placed[other])
    };
    while order.len() < dependencies.len() {
        let waiting = || (0..dependencies.len()).filter(|&item| !placed[item]);
        let Some(next) = waiting()
            .find(|&item| unmet(item, &placed).is_none())
            .or_else(|| {
                waiting()
                    .next()
                    .map(|item| in_cycle(item, |i| unmet(i, &placed)))
            })
        else {
            break;
        };
        placed[next] = true;
        order.push(next);
    }
    order
}

/// Follows unmet dependencies from `start` until one repeats: that one is on a cycle,
/// so an item that only depends on a cycle is not mistaken for part of it.
fn in_cycle(start: usize, unmet: impl Fn(usize) -> Option<usize>) -> usize {
    let mut seen = vec![start];
    let mut current = start;
    while let Some(next) = unmet(current) {
        if seen.contains(&next) {
            return next;
        }
        seen.push(next);
        current = next;
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Name, dependencies of each item and the expected order.
    type Case<'a> = (&'a str, &'a [&'a [usize]], &'a [usize]);

    #[test]
    fn places_dependencies_first() {
        let cases: [Case; 7] = [
            ("nothing", &[], &[]),
            ("independent keep their order", &[&[], &[], &[]], &[0, 1, 2]),
            ("chain", &[&[1], &[2], &[]], &[2, 1, 0]),
            ("self reference", &[&[0]], &[0]),
            ("shared dependency", &[&[2], &[2], &[]], &[2, 0, 1]),
            ("cycle", &[&[1], &[0]], &[0, 1]),
            (
                "depending on a cycle does not break it",
                &[&[1], &[2], &[1]],
                &[1, 0, 2],
            ),
        ];
        for (name, dependencies, expected) in cases {
            let dependencies: Vec<Vec<usize>> = dependencies.iter().map(|d| d.to_vec()).collect();
            assert_eq!(dependency_order(&dependencies), expected, "{name}");
        }
    }
}
