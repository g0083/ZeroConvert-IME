// A document that delays its write lock. Only the TSF calls used to commit the
// displayed range are implemented; the open/close compartment itself is native.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    core::{implement, Error, IUnknown, Result, GUID, PCWSTR, PWSTR, VARIANT},
    Win32::{
        Foundation::{BOOL, E_NOTIMPL, LPARAM, WPARAM},
        System::Com::IDataObject,
        UI::TextServices::*,
    },
};

#[derive(Default)]
pub(super) struct Document {
    pub text: RefCell<Vec<u16>>,
    pub pending: RefCell<Option<ITfEditSession>>,
    pub open_at_commit: Cell<Option<bool>>,
    pub slot: Option<ITfCompartment>,
}

#[implement(ITfComposition, ITfRange, ITfProperty)]
pub(super) struct DocumentRange {
    document: Rc<Document>,
    cursor: Cell<usize>,
}

impl DocumentRange {
    pub(super) fn new(document: &Rc<Document>) -> Self {
        Self {
            document: document.clone(),
            cursor: Cell::new(0),
        }
    }
}

macro_rules! unsupported {
    ($(fn $name:ident($($ty:ty),*) -> $out:ty;)*) => {
        $(fn $name(&self, $(_: $ty),*) -> Result<$out> { Err(Error::from(E_NOTIMPL)) })*
    };
}

impl ITfComposition_Impl for DocumentRange_Impl {
    fn GetRange(&self) -> Result<ITfRange> {
        Ok(DocumentRange::new(&self.document).into())
    }
    fn EndComposition(&self, _: u32) -> Result<()> {
        let slot = self.document.slot.as_ref().unwrap();
        self.document
            .open_at_commit
            .set(Some(i32::try_from(&unsafe { slot.GetValue()? })? != 0));
        Ok(())
    }
    unsupported! {
        fn ShiftStart(u32, Option<&ITfRange>) -> ();
        fn ShiftEnd(u32, Option<&ITfRange>) -> ();
    }
}

impl ITfRange_Impl for DocumentRange_Impl {
    fn Clone(&self) -> Result<ITfRange> {
        Ok(DocumentRange::new(&self.document).into())
    }
    fn GetText(&self, _: u32, _: u32, buf: PWSTR, max: u32, len: *mut u32) -> Result<()> {
        let text = self.document.text.borrow();
        let start = self.cursor.get();
        let count = (text.len() - start).min(max as usize);
        unsafe {
            std::ptr::copy_nonoverlapping(text[start..].as_ptr(), buf.0, count);
            *len = count as u32;
        }
        self.cursor.set(start + count);
        Ok(())
    }
    fn SetText(&self, _: u32, _: u32, buf: &PCWSTR, len: i32) -> Result<()> {
        *self.document.text.borrow_mut() =
            unsafe { std::slice::from_raw_parts(buf.0, len as usize) }.to_vec();
        Ok(())
    }
    fn Collapse(&self, _: u32, _: TfAnchor) -> Result<()> {
        Ok(())
    }
    unsupported! {
        fn GetFormattedText(u32) -> IDataObject;
        fn GetEmbedded(u32, *const GUID, *const GUID) -> IUnknown;
        fn InsertEmbedded(u32, u32, Option<&IDataObject>) -> ();
        fn ShiftStart(u32, i32, *mut i32, *const TF_HALTCOND) -> ();
        fn ShiftEnd(u32, i32, *mut i32, *const TF_HALTCOND) -> ();
        fn ShiftStartToRange(u32, Option<&ITfRange>, TfAnchor) -> ();
        fn ShiftEndToRange(u32, Option<&ITfRange>, TfAnchor) -> ();
        fn ShiftStartRegion(u32, TfShiftDir) -> BOOL;
        fn ShiftEndRegion(u32, TfShiftDir) -> BOOL;
        fn IsEmpty(u32) -> BOOL;
        fn IsEqualStart(u32, Option<&ITfRange>, TfAnchor) -> BOOL;
        fn IsEqualEnd(u32, Option<&ITfRange>, TfAnchor) -> BOOL;
        fn CompareStart(u32, Option<&ITfRange>, TfAnchor) -> i32;
        fn CompareEnd(u32, Option<&ITfRange>, TfAnchor) -> i32;
        fn AdjustForInsert(u32, u32) -> BOOL;
        fn GetGravity(*mut TfGravity, *mut TfGravity) -> ();
        fn SetGravity(u32, TfGravity, TfGravity) -> ();
        fn GetContext() -> ITfContext;
    }
}

impl ITfReadOnlyProperty_Impl for DocumentRange_Impl {
    unsupported! {
        fn GetType() -> GUID;
        fn EnumRanges(u32, *mut Option<IEnumTfRanges>, Option<&ITfRange>) -> ();
        fn GetValue(u32, Option<&ITfRange>) -> VARIANT;
        fn GetContext() -> ITfContext;
    }
}
impl ITfProperty_Impl for DocumentRange_Impl {
    fn Clear(&self, _: u32, _: Option<&ITfRange>) -> Result<()> {
        Ok(())
    }
    unsupported! {
        fn FindRange(u32, Option<&ITfRange>, *mut Option<ITfRange>, TfAnchor) -> ();
        fn SetValueStore(u32, Option<&ITfRange>, Option<&ITfPropertyStore>) -> ();
        fn SetValue(u32, Option<&ITfRange>, *const VARIANT) -> ();
    }
}

#[derive(Default)]
pub(super) struct Registrations {
    pub added: RefCell<Vec<(GUID, TF_PRESERVEDKEY)>>,
    pub removed: RefCell<Vec<(GUID, TF_PRESERVEDKEY)>>,
}

#[implement(ITfKeystrokeMgr)]
pub(super) struct KeyManager(pub Rc<Registrations>);

impl ITfKeystrokeMgr_Impl for KeyManager_Impl {
    fn PreserveKey(
        &self,
        _: u32,
        id: *const GUID,
        key: *const TF_PRESERVEDKEY,
        _: &PCWSTR,
        _: u32,
    ) -> Result<()> {
        let (id, key) = unsafe { (*id, *key) };
        self.0.added.borrow_mut().push((id, key));
        // Simulate one key already reserved by another input service.
        if key.uVKey == 0x1A {
            Err(Error::from(windows::Win32::Foundation::E_FAIL))
        } else {
            Ok(())
        }
    }
    fn UnpreserveKey(&self, id: *const GUID, key: *const TF_PRESERVEDKEY) -> Result<()> {
        self.0.removed.borrow_mut().push(unsafe { (*id, *key) });
        Ok(())
    }
    unsupported! {
        fn AdviseKeyEventSink(u32, Option<&ITfKeyEventSink>, BOOL) -> ();
        fn UnadviseKeyEventSink(u32) -> ();
        fn GetForeground() -> GUID;
        fn TestKeyDown(WPARAM, LPARAM) -> BOOL;
        fn TestKeyUp(WPARAM, LPARAM) -> BOOL;
        fn KeyDown(WPARAM, LPARAM) -> BOOL;
        fn KeyUp(WPARAM, LPARAM) -> BOOL;
        fn GetPreservedKey(Option<&ITfContext>, *const TF_PRESERVEDKEY) -> GUID;
        fn IsPreservedKey(*const GUID, *const TF_PRESERVEDKEY) -> BOOL;
        fn SetPreservedKeyDescription(*const GUID, &PCWSTR, u32) -> ();
        fn GetPreservedKeyDescription(*const GUID) -> windows::core::BSTR;
        fn SimulatePreservedKey(Option<&ITfContext>, *const GUID) -> BOOL;
    }
}
