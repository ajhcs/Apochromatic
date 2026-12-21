use super::solve::Solver;

pub fn place(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    super::algs::composite(s, n, kids);
}
