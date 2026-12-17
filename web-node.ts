export default {
  name: 'web-node',
  viteEnvironment: 'client' as const,
  setup() {
    return { teardown() {} }
  },
  teardown() {},
}
