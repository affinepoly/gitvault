/**
 * Local stand-in for legacy `verified-fetch`. Legacy components used it for
 * same-origin Rails endpoints (preferences, participation graphs) that the
 * REST backend does not have; here every call resolves to a 404 response so
 * those optional features stay off. Data for the pages comes from src/api.
 */
const notAvailable = () => Promise.resolve(new Response(null, { status: 404, statusText: 'Not available' }));

export const verifiedFetch = (_url: string, _init?: RequestInit): Promise<Response> => notAvailable();
export const verifiedFetchJSON = (_url: string, _init?: RequestInit): Promise<Response> => notAvailable();
export const reactFetchJSON = (_url: string, _init?: RequestInit): Promise<Response> => notAvailable();
export const reactFetch = (_url: string, _init?: RequestInit): Promise<Response> => notAvailable();
