use async_trait::async_trait;
use df_driver_api::Closer;

use crate::link::Link;

#[async_trait]
impl Closer for Link {
    async fn close(&self) {
        if !self.is_closed() {
            Link::close(self);
        }
    }

    fn is_closed(&self) -> bool {
        Link::is_closed(self)
    }
}
