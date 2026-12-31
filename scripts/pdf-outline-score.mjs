import fs from 'node:fs'
import path from 'node:path'
const base = path.resolve('src-tauri/target/outline-fixtures')
const load = (file) => JSON.parse(fs.readFileSync(file, 'utf8'))
const labels = load(path.join(base, 'labels.json'))
const normalize = (s) =>
  s
    .normalize('NFKC')
    .replace(/\s/g, '')
    .replace(/[、。]/g, '.')
const records = load(process.argv[2] || path.join(base, 'evaluation.json'))
const scores = records.map((r) => {
  const { name, levels } = r
  const doc = labels[name],
    entries = r.entries || []
  const expected = doc.entries.map((e, i) => ({ ...e, i })).filter((e) => e.depth < levels)
  const used = new Set(),
    parents = []
  let chapters = 0,
    hits = 0,
    pages = 0,
    structure = 0,
    valid = 0,
    pending = 0
  const extra = [],
    wrong = []
  for (const [idx, e] of entries.entries()) {
    const match = expected.find((x) => !used.has(x.i) && normalize(x.title) === normalize(e.title))
    const parent = e.depth ? parents[e.depth - 1] : null
    if (match) {
      used.add(match.i)
      hits++
      if (e.depth === 0 && match.depth === 0) chapters++
      if (e.page === match.page) pages++
      else wrong.push([e.title, match.page, e.page])
      if (e.depth === match.depth && parent === match.parent) structure++
    } else extra.push(e.title)
    parents.length = e.depth
    parents[e.depth] = match?.i
    if (!e.reviewed) pending++
    if (
      e.origin !== 'manual' &&
      !e.edited &&
      e.page >= 1 &&
      e.page <= doc.total &&
      e.depth >= 0 &&
      e.depth < levels &&
      e.depth <= (idx ? entries[idx - 1].depth + 1 : 0) &&
      (!idx || e.page >= entries[idx - 1].page)
    )
      valid++
  }
  return {
    name,
    levels,
    holdout: doc.holdout,
    chapters,
    roots: expected.filter((e) => !e.depth).length,
    hits,
    target: expected.length,
    generated: entries.length,
    pages,
    structure,
    valid,
    pending,
    batches: r.batches,
    sent: r.sent,
    ms: r.ms,
    failed: r.problem ? 1 : 0,
    misses: expected.filter((e) => !used.has(e.i)).map((e) => e.title),
    extra,
    wrong,
    problem: r.problem,
  }
})
function total(rows) {
  const counts = {}
  for (const r of rows)
    for (const [key, n] of Object.entries(r))
      if (typeof n === 'number' && key !== 'levels') counts[key] = (counts[key] || 0) + n
  return counts
}
const standard = scores.filter((s) => s.levels === 3)
console.log(
  JSON.stringify(
    { scores, combined: total(standard), holdout: total(standard.filter((s) => s.holdout)) },
    null,
    2,
  ),
)
