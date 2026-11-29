import { createContext, use } from 'react';
import type { RouterProviderProps } from 'react-router-dom';

type CurrentRoute = Pick<RouterProviderProps['router']['state'], 'location' | 'matches'>;

/** Router state can advance before a deferred page commits or its effects clean up. */
export const CurrentRouteContext = createContext<(() => CurrentRoute) | null>(null);

/** Read authoritative navigation state at the moment an asynchronous command completes. */
export function useCurrentRoute() {
  const currentRoute = use(CurrentRouteContext);
  if (!currentRoute) throw new Error('CurrentRouteContext is required');
  return currentRoute;
}
