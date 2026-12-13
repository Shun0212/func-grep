export function fetchUser(id) {
  return fetch(`/users/${id}`);
}
const retry = async (fn, n) => { for (let i = 0; i < n; i++) { try { return await fn() } catch {} } };
class Widget {
  render() { return null }
  handle = () => { fetchUser(1) }
}
[1, 2].map((x) => fetchUser(x));
