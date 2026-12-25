//! **A VST3 plugin's first look at its editor, and its last breath** — the two
//! things whose order a plugin can only find out about by crashing.

use vst3::ComPtr;
use vst3::Steinberg::Vst::{
    IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentTrait, IEditController,
    IEditControllerTrait, ViewType,
};
use vst3::Steinberg::{
    kPlatformTypeX11EmbedWindowID, kResultTrue, IPlugView, IPlugViewTrait, IPluginBaseTrait,
};

use crate::ending::{gone, Half, Remains};
use crate::vst3_link::Link;

/// Whether a plugin has an editor we can show, and the editor that was made to
/// find out, which is the one to show.
///
/// Asking takes making one. One made only to ask and thrown away would be gone
/// before the calls its constructor put off until later: Fire's end the program.
/// It would also build every editor twice.
#[derive(Default)]
pub(crate) struct Offer {
    asked: Option<bool>,
    made: Option<ComPtr<IPlugView>>,
}

impl Offer {
    pub fn embeds(&mut self, controller: Option<&ComPtr<IEditController>>) -> bool {
        if self.asked.is_none() {
            self.made = controller.and_then(make);
            self.asked = Some(self.made.is_some());
        }
        self.asked == Some(true)
    }

    /// An editor to attach: the one that has not been shown, or another.
    pub fn take(&mut self, controller: &ComPtr<IEditController>) -> Option<ComPtr<IPlugView>> {
        self.made.take().or_else(|| make(controller))
    }
}

fn make(controller: &ComPtr<IEditController>) -> Option<ComPtr<IPlugView>> {
    // SAFETY: a live controller, on the main thread; the view comes owned.
    unsafe {
        let view = ComPtr::from_raw(controller.createView(ViewType::kEditor))?;
        let embeds = view.isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID) == kResultTrue;
        embeds.then_some(view)
    }
}

/// What has to be taken apart, in the order VST3 asks for: stopped, deactivated,
/// the halves parted, each terminated, and then released.
pub(crate) struct Vst3Remains {
    component: ComPtr<IComponent>,
    pub controller: Option<ComPtr<IEditController>>,
    /// Whether the controller is an object of its own, with an end of its own.
    pub split: bool,
    /// Whether it got as far as being activated.
    pub active: bool,
    pub link: Link,
    pub engine: Half,
    /// What the plugin has plain pointers to, so the last to go.
    pub kept: Vec<Box<dyn std::any::Any>>,
}

impl Vst3Remains {
    /// From here on it has to be terminated, whichever way the rest goes.
    pub fn initialized(component: &ComPtr<IComponent>) -> Vst3Remains {
        Vst3Remains {
            component: component.clone(),
            controller: None,
            split: false,
            active: false,
            link: Link::default(),
            engine: Half::default(),
            kept: Vec::new(),
        }
    }
}

// SAFETY: as for the handle. Between being sent and coming home it is only held,
// and asked whether the engine's half has gone.
unsafe impl Send for Vst3Remains {}

impl Remains for Vst3Remains {
    fn alone(&mut self) -> bool {
        gone(&mut self.engine)
    }
}

impl Drop for Vst3Remains {
    fn drop(&mut self) {
        // SAFETY: on the main thread, with the engine's half gone.
        unsafe {
            if self.active {
                if let Some(processor) = self.component.cast::<IAudioProcessor>() {
                    let _ = processor.setProcessing(0);
                }
                let _ = self.component.setActive(0);
            }
            self.link.cut();
            if let Some(controller) = &self.controller {
                let _ = controller.setComponentHandler(std::ptr::null_mut());
                if self.split {
                    let _ = controller.terminate();
                }
            }
            let _ = self.component.terminate();
        }
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::ending::{tests::settle, Home};
    use crate::vst3_link::{connect, Post};
    use vst3::Steinberg::Vst::*;
    use vst3::Steinberg::*;
    use vst3::{Class, ComWrapper};

    type Log = Arc<Mutex<Vec<String>>>;

    /// Either half of a plugin, or its editor: whatever is asked of it goes in
    /// the log, and so does its going.
    struct Fake {
        name: &'static str,
        log: Log,
        other: Mutex<Option<ComPtr<IConnectionPoint>>>,
    }

    impl Fake {
        fn make(name: &'static str, log: &Log) -> ComWrapper<Fake> {
            ComWrapper::new(Fake {
                name,
                log: Arc::clone(log),
                other: Mutex::default(),
            })
        }

        fn say(&self, what: &str) -> tresult {
            let line = format!("{} {what}", self.name);
            self.log.lock().unwrap().push(line);
            kResultOk
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.say("gone");
        }
    }

    impl Class for Fake {
        type Interfaces = (
            IComponent,
            IAudioProcessor,
            IEditController,
            IConnectionPoint,
            IPlugView,
        );
    }

    /// Calls nobody here makes.
    macro_rules! unused {
        ($($name:ident($($arg:ty),*) $(-> $out:ty)?;)*) => {
            $(unsafe fn $name(&self, $(_: $arg),*) $(-> $out)? { unreachable!() })*
        };
    }

    impl IPluginBaseTrait for Fake {
        unused! { initialize(*mut FUnknown) -> tresult; }
        unsafe fn terminate(&self) -> tresult {
            self.say("terminated")
        }
    }

    impl IComponentTrait for Fake {
        unsafe fn setActive(&self, on: TBool) -> tresult {
            self.say(&format!("active {on}"))
        }
        unused! {
            getControllerClassId(*mut TUID) -> tresult;
            setIoMode(IoMode) -> tresult;
            getBusCount(MediaType, BusDirection) -> int32;
            getBusInfo(MediaType, BusDirection, int32, *mut BusInfo) -> tresult;
            getRoutingInfo(*mut RoutingInfo, *mut RoutingInfo) -> tresult;
            activateBus(MediaType, BusDirection, int32, TBool) -> tresult;
            setState(*mut IBStream) -> tresult;
            getState(*mut IBStream) -> tresult;
        }
    }

    impl IAudioProcessorTrait for Fake {
        unsafe fn setProcessing(&self, on: TBool) -> tresult {
            self.say(&format!("processing {on}"))
        }
        unused! {
            setBusArrangements(*mut SpeakerArrangement, int32, *mut SpeakerArrangement, int32) -> tresult;
            getBusArrangement(BusDirection, int32, *mut SpeakerArrangement) -> tresult;
            canProcessSampleSize(int32) -> tresult;
            getLatencySamples() -> uint32;
            setupProcessing(*mut ProcessSetup) -> tresult;
            process(*mut ProcessData) -> tresult;
            getTailSamples() -> uint32;
        }
    }

    impl IEditControllerTrait for Fake {
        unsafe fn setComponentHandler(&self, to: *mut IComponentHandler) -> tresult {
            assert!(to.is_null());
            self.say("handler taken back")
        }
        unsafe fn createView(&self, _: FIDString) -> *mut IPlugView {
            self.say("makes an editor");
            let view = Fake::make("editor", &self.log);
            view.to_com_ptr::<IPlugView>().unwrap().into_raw()
        }
        unused! {
            setComponentState(*mut IBStream) -> tresult;
            setState(*mut IBStream) -> tresult;
            getState(*mut IBStream) -> tresult;
            getParameterCount() -> int32;
            getParameterInfo(int32, *mut ParameterInfo) -> tresult;
            getParamStringByValue(ParamID, ParamValue, *mut String128) -> tresult;
            getParamValueByString(ParamID, *mut TChar, *mut ParamValue) -> tresult;
            normalizedParamToPlain(ParamID, ParamValue) -> ParamValue;
            plainParamToNormalized(ParamID, ParamValue) -> ParamValue;
            getParamNormalized(ParamID) -> ParamValue;
            setParamNormalized(ParamID, ParamValue) -> tresult;
        }
    }

    impl IConnectionPointTrait for Fake {
        unsafe fn connect(&self, other: *mut IConnectionPoint) -> tresult {
            let other = vst3::ComRef::from_raw(other).map(|o| o.to_com_ptr());
            *self.other.lock().unwrap() = other;
            kResultOk
        }
        unsafe fn disconnect(&self, other: *mut IConnectionPoint) -> tresult {
            let held = self.other.lock().unwrap().take();
            assert_eq!(held.map(|o| o.as_ptr()), Some(other), "what it was given");
            self.say("parted")
        }
        unused! { notify(*mut IMessage) -> tresult; }
    }

    impl IPlugViewTrait for Fake {
        unsafe fn isPlatformTypeSupported(&self, _: FIDString) -> tresult {
            kResultTrue
        }
        unused! {
            attached(*mut c_void, FIDString) -> tresult;
            removed() -> tresult;
            onWheel(f32) -> tresult;
            onKeyDown(char16, int16, int16) -> tresult;
            onKeyUp(char16, int16, int16) -> tresult;
            getSize(*mut ViewRect) -> tresult;
            onSize(*mut ViewRect) -> tresult;
            onFocus(TBool) -> tresult;
            setFrame(*mut IPlugFrame) -> tresult;
            canResize() -> tresult;
            checkSizeConstraint(*mut ViewRect) -> tresult;
        }
    }

    /// A plugin of two halves, introduced and running, as it is when it is let go.
    fn running(log: &Log) -> Vst3Remains {
        let (component, controller) = (Fake::make("component", log), Fake::make("controller", log));
        let mut remains = Vst3Remains::initialized(&component.to_com_ptr().unwrap());
        remains.controller = controller.to_com_ptr();
        (remains.split, remains.active) = (true, true);
        let halves = [component.to_com_ptr(), controller.to_com_ptr()].map(Option::unwrap);
        // SAFETY: two live halves, on one thread.
        remains.link = unsafe { connect(&halves[0], &halves[1], &Post::new()) };
        remains
    }

    #[test]
    fn a_vst3_plugin_is_stopped_parted_and_terminated_and_then_it_is_gone() {
        let log = Log::default();
        let home = Home::new("/a/split/plugin.vst3");
        home.send(Box::new(running(&log)));
        settle();
        assert!(log.lock().unwrap().is_empty(), "the last one waits");

        Home::new("/a/split/plugin.vst3");
        settle();
        let want = [
            "component processing 0",
            "component active 0",
            "component parted",
            "controller parted",
            "controller handler taken back",
            "controller terminated",
            "component terminated",
            // Each held the other until they were parted, and would for ever.
            "component gone",
            "controller gone",
        ];
        assert_eq!(*log.lock().unwrap(), want);
    }

    #[test]
    fn the_editor_made_to_see_if_there_is_one_is_the_one_that_is_shown() {
        let log = Log::default();
        let controller = Fake::make("controller", &log).to_com_ptr().unwrap();
        let mut offer = Offer::default();
        assert!(offer.embeds(Some(&controller)));
        assert!(offer.embeds(Some(&controller)));
        let first = offer.take(&controller).expect("it has one");
        assert_eq!(*log.lock().unwrap(), ["controller makes an editor"]);

        // Closed and opened again is another one.
        drop(first);
        drop(offer.take(&controller).expect("and another"));
        let gone = ["controller makes an editor", "editor gone"];
        assert_eq!(*log.lock().unwrap(), [gone, gone].concat());

        assert!(!Offer::default().embeds(None), "nothing to ask");
    }
}
