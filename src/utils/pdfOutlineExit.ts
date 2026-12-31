// The title bar destroys the WebView explicitly, bypassing beforeunload.
const editors = new Set<() => Promise<boolean>>()
export function registerOutlineExit(guard: () => Promise<boolean>) {
  editors.add(guard)
  return () => editors.delete(guard)
}
export async function allowOutlineExit() {
  for (const guard of editors) if (!(await guard())) return false
  return true
}
