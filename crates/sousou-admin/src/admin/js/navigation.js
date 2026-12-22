// ?????????/???????????????????????????????
const handlers = {
  renderRoute: async () => {},
  parseRoute: () => ({ section: null, params: new URLSearchParams() }),
  renderLogin: () => {},
};

export function configureNavigation(next) {
  if (next && typeof next === 'object') Object.assign(handlers, next);
}

export async function renderCurrentRoute(opts) {
  return handlers.renderRoute(opts);
}

export function currentRoute() {
  return handlers.parseRoute();
}

export function showLogin(message = '') {
  return handlers.renderLogin(message);
}
