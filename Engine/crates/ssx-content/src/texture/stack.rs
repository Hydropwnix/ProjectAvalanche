pub type Size = (u32, u32);

pub fn stack_of(layers: &[&[Size]]) -> Option<Vec<Size>> {
    let base = layers.iter().map(|l| l.first().map(|s| s.0)).collect::<Option<Vec<u32>>>()?.into_iter().min()?;
    let trimmed: Vec<&[Size]> =
        layers.iter().map(|l| l.iter().position(|s| s.0 == base).map(|at| &l[at..])).collect::<Option<_>>()?;
    let mips = trimmed.iter().map(|l| l.len()).min()?;
    let first = &trimmed.first()?[..mips];
    trimmed.iter().all(|l| &l[..mips] == first).then(|| first.to_vec())
}

fn shown(s: Size) -> String {
    format!("{}×{}", s.0, s.1)
}

fn chain_text(levels: &[Size]) -> String {
    match levels {
        [] => "no levels".to_string(),
        [one] => format!("{} (1 level)", shown(*one)),
        [first, .., last] => format!("{} … {} ({} levels)", shown(*first), shown(*last), levels.len()),
    }
}

pub fn fit_stack(levels: &[Size], stack: &[Size]) -> Result<(), String> {
    let (Some(&top), Some(&own)) = (stack.first(), levels.first()) else {
        return Ok(());
    };
    let Some(at) = levels.iter().position(|&s| s == top) else {
        return Err(format!("{}, without the {} level its array stacks at", shown(own), shown(top)));
    };
    let from = &levels[at..];
    if from.len() < stack.len() || from[..stack.len()] != *stack {
        return Err(format!(
            "{}: its levels from {} on are {}, not the {} its array keeps",
            shown(own),
            shown(top),
            chain_text(from),
            chain_text(stack)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(w: u32, h: u32) -> Vec<Size> {
        let mut out = vec![(w, h)];
        while let Some(&(w, h)) = out.last() {
            if (w, h) == (1, 1) {
                break;
            }
            out.push(((w / 2).max(1), (h / 2).max(1)));
        }
        out
    }

    #[test]
    fn the_stack_is_the_smallest_layer_from_its_size_on() {
        let (a, b) = (chain(1024, 1024), chain(2048, 2048));
        assert_eq!(stack_of(&[&a, &b]), Some(a.clone()));
        let short = &a[..3];
        assert_eq!(stack_of(&[&a, short]), Some(a[..3].to_vec()));
        assert_eq!(stack_of(&[&a, &chain(1000, 1000)]), None);
        assert_eq!(stack_of(&[&a, &chain(1024, 512)]), None);
        assert_eq!(stack_of(&[]), None);
        assert_eq!(stack_of(&[&a, &[]]), None);
    }

    #[test]
    fn a_layer_stacks_with_the_size_and_every_kept_level() {
        let stack = chain(1024, 1024);
        assert_eq!(fit_stack(&chain(1024, 1024), &stack), Ok(()));
        assert_eq!(fit_stack(&chain(4096, 4096), &stack), Ok(()));
        let e = fit_stack(&chain(512, 512), &stack).unwrap_err();
        assert_eq!(e, "512×512, without the 1024×1024 level its array stacks at");
        let e = fit_stack(&chain(1024, 512), &stack).unwrap_err();
        assert!(e.starts_with("1024×512, without the 1024×1024 level"), "{e}");
        let e = fit_stack(&chain(1024, 1024)[..4], &stack).unwrap_err();
        assert_eq!(
            e,
            "1024×1024: its levels from 1024×1024 on are 1024×1024 … 128×128 (4 levels), not the 1024×1024 … 1×1 \
             (11 levels) its array keeps"
        );
        assert_eq!(fit_stack(&chain(8, 8), &[]), Ok(()));
    }
}
