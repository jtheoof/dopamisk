//! The clipboard through the data-control protocol: `ext-data-control-v1`,
//! or the `wlr-data-control` it comes from on compositors that don't have
//! it yet. They're the same but for the names.

use super::{html_kind, read_pipe, text_kind, Backend, Put, LONGEST, LONGEST_HTML};
use anyhow::{anyhow, Context, Result};
use nix::fcntl::{fcntl, FcntlArg, OFlag};
use std::collections::HashMap;
use std::io::Write as _;
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, OwnedFd};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle};

/// Marks what this program copied: there's no need to read it.
const OURS: &str = "application/x-dopamisk";

/// None: the compositor has neither protocol.
pub fn open() -> Result<Option<Box<dyn Backend>>> {
    let conn = Connection::connect_to_env().context("connect")?;
    if let Some(ext) = ext::DataControl::open(&conn)? {
        return Ok(Some(Box::new(ext)));
    }
    Ok(match wlr::DataControl::open(&conn)? {
        Some(wlr) => Some(Box::new(wlr)),
        None => None,
    })
}

/// Hand what's copied to the program that asked, however slowly it reads.
fn send(what: &Put, to: OwnedFd) {
    let what = what.clone();
    let write = move || {
        // Some give a pipe that fails when it's full, where this is to
        // wait for the reader.
        let _ = fcntl(to.as_raw_fd(), FcntlArg::F_SETFL(OFlag::empty()));
        let _ = std::fs::File::from(to).write_all(what.bytes());
    };
    if let Err(e) = std::thread::Builder::new()
        .name("clipboard-send".into())
        .spawn(write)
    {
        eprintln!("Scanner: couldn't hand over what was copied: {e}");
    }
}

macro_rules! data_control {
    ($module:ident, $($protocol:ident)::+,
     $manager:ident $Manager:ident, $device:ident $Device:ident,
     $source:ident $Source:ident, $offer:ident $Offer:ident) => {
        mod $module {
            use super::*;
            use $($protocol)::+::{
                $device::{self, $Device},
                $manager::$Manager,
                $offer::{self, $Offer},
                $source::{self, $Source},
            };

            #[derive(Default)]
            struct State {
                /// What each offer can be had as.
                kinds: HashMap<ObjectId, Vec<String>>,
                /// The clipboard's.
                selection: Option<$Offer>,
                changed: bool,
                finished: bool,
                copied: Option<($Source, Put)>,
            }

            impl State {
                fn forget(&mut self, offer: $Offer) {
                    self.kinds.remove(&offer.id());
                    offer.destroy();
                }
            }

            pub struct DataControl {
                conn: Connection,
                queue: EventQueue<State>,
                manager: $Manager,
                device: $Device,
                state: State,
            }

            impl DataControl {
                pub fn open(conn: &Connection) -> Result<Option<Self>> {
                    let (globals, mut queue) = registry_queue_init::<State>(conn)?;
                    let handle = queue.handle();
                    let Ok(manager) = globals.bind::<$Manager, _, _>(&handle, 1..=1, ()) else {
                        return Ok(None);
                    };
                    // Of several seats, the first: one player, one clipboard.
                    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).context("no seat")?;
                    let device = manager.get_data_device(&seat, &handle, ());
                    let mut state = State::default();
                    // What was copied before isn't for us.
                    queue.roundtrip(&mut state)?;
                    state.changed = false;
                    Ok(Some(DataControl {
                        conn: conn.clone(),
                        queue,
                        manager,
                        device,
                        state,
                    }))
                }
            }

            impl DataControl {
                fn read_as(
                    &mut self,
                    kind: fn(&[String]) -> Option<&str>,
                    longest: usize,
                ) -> Option<String> {
                    let offer = self.state.selection.as_ref()?;
                    let kinds = self.state.kinds.get(&offer.id())?;
                    if kinds.iter().any(|k| k == OURS) {
                        return None;
                    }
                    let kind = kind(kinds)?;
                    let (read, write) = std::io::pipe().ok()?;
                    offer.receive(kind.to_string(), write.as_fd());
                    self.conn.flush().ok()?;
                    drop(write);
                    String::from_utf8(read_pipe(read, longest)?).ok()
                }
            }

            impl Backend for DataControl {
                fn fd(&self) -> BorrowedFd<'_> {
                    self.queue.as_fd()
                }

                fn dispatch(&mut self) -> Result<bool> {
                    if let Some(events) = self.queue.prepare_read() {
                        match events.read() {
                            Ok(_) => {}
                            Err(wayland_client::backend::WaylandError::Io(e))
                                if e.kind() == std::io::ErrorKind::WouldBlock => {}
                            Err(e) => return Err(e.into()),
                        }
                    }
                    self.queue.dispatch_pending(&mut self.state)?;
                    self.conn.flush()?;
                    if self.state.finished {
                        return Err(anyhow!("the compositor ended it"));
                    }
                    Ok(std::mem::take(&mut self.state.changed))
                }

                fn read(&mut self) -> Option<String> {
                    self.read_as(text_kind, LONGEST)
                }

                fn read_html(&mut self) -> Option<String> {
                    self.read_as(html_kind, LONGEST_HTML)
                }

                fn put(&mut self, what: Put) -> Result<()> {
                    let source = self.manager.create_data_source(&self.queue.handle(), ());
                    for kind in what.kinds() {
                        source.offer(kind.to_string());
                    }
                    source.offer(OURS.into());
                    self.device.set_selection(Some(&source));
                    self.state.copied = Some((source, what));
                    self.conn.flush()?;
                    Ok(())
                }
            }

            impl Dispatch<$Device, ()> for State {
                fn event(
                    state: &mut Self,
                    _: &$Device,
                    event: $device::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    match event {
                        $device::Event::DataOffer { id } => {
                            state.kinds.insert(id.id(), Vec::new());
                        }
                        $device::Event::Selection { id } => {
                            if let Some(before) = state.selection.take() {
                                state.forget(before);
                            }
                            state.changed = id.is_some();
                            state.selection = id;
                        }
                        // The middle click's: not for us.
                        $device::Event::PrimarySelection { id: Some(id) } => state.forget(id),
                        $device::Event::Finished => state.finished = true,
                        _ => {}
                    }
                }

                event_created_child!(State, $Device, [
                    $device::EVT_DATA_OFFER_OPCODE => ($Offer, ()),
                ]);
            }

            impl Dispatch<$Offer, ()> for State {
                fn event(
                    state: &mut Self,
                    offer: &$Offer,
                    event: $offer::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    if let $offer::Event::Offer { mime_type } = event {
                        state.kinds.entry(offer.id()).or_default().push(mime_type);
                    }
                }
            }

            impl Dispatch<$Source, ()> for State {
                fn event(
                    state: &mut Self,
                    source: &$Source,
                    event: $source::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    let ours = |(s, _): &&($Source, Put)| s == source;
                    match event {
                        $source::Event::Send { mime_type, fd } => {
                            if let Some((_, what)) = state.copied.as_ref().filter(ours) {
                                if what.kinds().contains(&mime_type.as_str()) {
                                    send(what, fd);
                                }
                            }
                        }
                        $source::Event::Cancelled => {
                            if state.copied.as_ref().is_some_and(|c| ours(&c)) {
                                state.copied = None;
                            }
                            source.destroy();
                        }
                        _ => {}
                    }
                }
            }

            impl Dispatch<$Manager, ()> for State {
                fn event(
                    _: &mut Self,
                    _: &$Manager,
                    _: <$Manager as Proxy>::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }

            impl Dispatch<WlSeat, ()> for State {
                fn event(
                    _: &mut Self,
                    _: &WlSeat,
                    _: <WlSeat as Proxy>::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }

            impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
                fn event(
                    _: &mut Self,
                    _: &wl_registry::WlRegistry,
                    _: wl_registry::Event,
                    _: &GlobalListContents,
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }
        }
    };
}

data_control!(
    ext, wayland_protocols::ext::data_control::v1::client,
    ext_data_control_manager_v1 ExtDataControlManagerV1,
    ext_data_control_device_v1 ExtDataControlDeviceV1,
    ext_data_control_source_v1 ExtDataControlSourceV1,
    ext_data_control_offer_v1 ExtDataControlOfferV1
);

data_control!(
    wlr, wayland_protocols_wlr::data_control::v1::client,
    zwlr_data_control_manager_v1 ZwlrDataControlManagerV1,
    zwlr_data_control_device_v1 ZwlrDataControlDeviceV1,
    zwlr_data_control_source_v1 ZwlrDataControlSourceV1,
    zwlr_data_control_offer_v1 ZwlrDataControlOfferV1
);
