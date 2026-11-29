import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import { RouterProvider, type RouterProviderProps } from 'react-router-dom';

import { PresentationProvider } from './app/presentation/PresentationProvider';
import { NotificationProvider } from './app/notifications/NotificationProvider';
import { CurrentRouteContext } from './app/CurrentRoute';

interface AppProps {
  queryClient: QueryClient;
  router: RouterProviderProps['router'];
}

/** Installs the console's presentation, server-state, notification, and routing providers. */
export function App({ queryClient, router }: AppProps) {
  return (
    <PresentationProvider>
      <QueryClientProvider client={queryClient}>
        <NotificationProvider>
          <CurrentRouteContext value={() => router.state}>
            <RouterProvider router={router} />
          </CurrentRouteContext>
        </NotificationProvider>
      </QueryClientProvider>
    </PresentationProvider>
  );
}
