use std::collections::VecDeque;
use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, Entity, ImageCache, ImageCacheError, RenderImage, Resource,
    RetainAllImageCache, Window,
};

/// Bounded LRU image cache backed by `RetainAllImageCache` so scrolling past the cap
/// evicts only the oldest entries instead of wiping currently visible thumbnails.
pub(crate) struct BoundedImageCache {
    inner: Entity<RetainAllImageCache>,
    order: VecDeque<Resource>,
    max_entries: usize,
}

impl BoundedImageCache {
    pub(crate) fn new(max_entries: usize, cx: &mut App) -> Entity<Self> {
        let inner = RetainAllImageCache::new(cx);
        cx.new(|_| Self {
            inner,
            order: VecDeque::new(),
            max_entries: max_entries.max(1),
        })
    }

    pub(crate) fn remove(&mut self, resource: &Resource, window: &mut Window, cx: &mut App) {
        self.order.retain(|r| r != resource);
        self.inner.update(cx, |cache, cx| cache.remove(resource, window, cx));
    }

    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut App) {
        self.order.clear();
        self.inner.update(cx, |cache, cx| cache.clear(window, cx));
    }

    pub(crate) fn len(&self, cx: &App) -> usize {
        self.inner.read(cx).len()
    }

    pub(crate) fn is_empty(&self, cx: &App) -> bool {
        self.inner.read(cx).is_empty()
    }

    pub(crate) fn has_cached(&self, resource: &Resource) -> bool {
        self.order.contains(resource)
    }
}

impl ImageCache for BoundedImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        if let Some(pos) = self.order.iter().position(|r| r == resource) {
            if let Some(item) = self.order.remove(pos) {
                self.order.push_back(item);
            }
        } else {
            self.order.push_back(resource.clone());
        }
        while self.order.len() > self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.inner.update(cx, |c, cx| c.remove(&oldest, window, cx));
            }
        }
        self.inner.update(cx, |c, cx| c.load(resource, window, cx))
    }
}

#[cfg(test)]
impl BoundedImageCache {
    pub(crate) fn contains(&self, resource: &Resource) -> bool {
        self.order.contains(resource)
    }
}
