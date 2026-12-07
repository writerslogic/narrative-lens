const knowledge = /\b(?:aware|discover\w*|forgot\w*|hear\w*|heard|knew|know\w*|learn\w*|listen\w*|memor\w*|recall\w*|remember\w*|reveal\w*|secret\w*|tell\w*|told|understood)\b/i;
const possession = /\b(?:acquir\w*|arm(?:ed|s)|borrow\w*|brought|carr\w*|chest|drew|gave|got|grasp\w*|hand\w*|held|hid\w*|hold\w*|kept|key\w*|locked|obtain\w*|pistol\w*|pocket\w*|put|retriev\w*|stol\w*|took|weapon\w*)\b/i;
const location = /\b(?:absent|afar|arriv\w*|beside|came|close to|depart\w*|distant|down from|entered|far|home|inside|lay|left|near|outside|reach\w*|return\w*|stay\w*|stood|towards|travell?\w*|went|within)\b/i;
const timing = /\b(?:already|at once|before|first|immediately|never|no one|only|remain\w*|same moment|still|throughout|until|without)\b/i;

export function chronicle(lines, budget = 24) {
  const units = lines.map(line => ({
    line,
    categories: [knowledge, possession, location].map(re => re.test(line.text)),
    fixed: timing.test(line.text),
    asserted: line.anchors.some(a => a.semantics.scope.kind === 'narrated' || a.semantics.scope.kind === 'author_confirmed'),
    scope: /^\s*[“‘"']/u.test(line.text),
  }));
  const select = new Set();
  for (const axis of [0, 1, 2]) {
    const eligible = units.filter(w => w.categories[axis]).map(w => {
      const score = 2 * Number(w.fixed) + Number(w.asserted) - 0.5 * Number(w.scope)
        + w.categories.filter(Boolean).length * 0.1;
      return { ...w, score };
    }).sort((a, b) => b.score - a.score || a.line.i - b.line.i);
    for (const unit of eligible.slice(0, Math.floor(budget / 3))) select.add(unit.line.i);
  }
  return lines.filter(line => select.has(line.i));
}
