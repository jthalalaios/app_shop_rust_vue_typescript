/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** API base path; same-origin "/api/v1" unless built for another host */
  readonly VITE_API_BASE_URL?: string
  readonly VITE_APP_NAME?: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
