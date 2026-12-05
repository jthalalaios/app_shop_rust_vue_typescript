import type { Role } from '@/api/types'

/** One line of a chat (global room or support conversation), as MessageList shows it */
export interface ChatLine {
  id: number
  body: string
  created_at: string
  author: string
  role: Role | null
  mine: boolean
}
