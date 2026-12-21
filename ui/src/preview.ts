/** Initial screen state requested by the browser preview (development only). */
export interface PreviewState {
  page?: string;
  view?: string;
  step?: number;
  run?: string;
}

export function preview(): PreviewState {
  return (window as unknown as { __BLASTAPP_PREVIEW__?: PreviewState }).__BLASTAPP_PREVIEW__ ?? {};
}
