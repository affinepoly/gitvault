// Stand-in for legacy packages/blackbird-search/contexts/LoggedInContext.tsx: signed in means the
// app has a token.
import {useApi} from '../../../app/ApiContext'

export function useLoggedInContext(): boolean {
  return Boolean(useApi().token)
}
