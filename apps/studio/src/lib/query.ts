import { keepPreviousData, QueryClient } from '@tanstack/react-query';
import { HubError } from './hub';

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      refetchOnWindowFocus: true,
      // Changing a filter or period keeps the previous result on screen (dimmed) instead of flashing a spinner.
      placeholderData: keepPreviousData,
      retry: (count, err) => {
        // Permission, validation and not-found errors will not go away by retrying.
        if (err instanceof HubError && err.status >= 400 && err.status < 500) return false;
        return count < 2;
      },
    },
    mutations: { retry: false },
  },
});

/** Query keys in one place so mutations can invalidate precisely. */
export const keys = {
  channels: ['channels'] as const,
  posts: (params: object = {}) => ['posts', params] as const,
  allPosts: ['posts'] as const,
  post: (id: string) => ['post', id] as const,
  campaigns: ['campaigns'] as const,
  templates: ['templates'] as const,
  creatorInfo: (channelId: string) => ['tiktok-creator-info', channelId] as const,
  playlists: (channelId: string) => ['youtube-playlists', channelId] as const,
  assetFolders: ['asset-folders'] as const,
  assets: (params: object = {}) => ['assets', params] as const,
  allAssets: ['assets'] as const,
  assetUsage: ['asset-usage'] as const,
  overview: (params: object) => ['analytics-overview', params] as const,
  postAnalytics: (id: string) => ['post-analytics', id] as const,
  postYouTube: (id: string) => ['post-youtube-analytics', id] as const,
};

/** Invalidates everything that shows posts (library, calendar, single post). */
export function invalidatePosts(postId?: string) {
  void queryClient.invalidateQueries({ queryKey: keys.allPosts });
  void queryClient.invalidateQueries({ queryKey: keys.campaigns });
  if (postId) void queryClient.invalidateQueries({ queryKey: keys.post(postId) });
}
