//! A small safe layer over the parts of libclang the generator uses.

use std::ffi::{c_uint, CStr, CString};
use std::ptr;

use clang_sys::*;

pub struct Unit {
    index: CXIndex,
    tu: CXTranslationUnit,
}

#[derive(Clone, Copy)]
pub struct Cursor(pub CXCursor);

#[derive(Clone, Copy)]
pub struct Type(pub CXType);

fn text(s: CXString) -> String {
    // SAFETY: `s` was just returned by libclang and is disposed exactly once.
    unsafe {
        let p = clang_getCString(s);
        let out = if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        };
        clang_disposeString(s);
        out
    }
}

impl Unit {
    /// Parses `source` as a C++ file. Any error in it is returned as text.
    pub fn parse(source: &str, args: &[String]) -> Result<Unit, String> {
        let name = c"cute_bindgen.cpp";
        let args: Vec<CString> = args.iter().filter_map(|a| CString::new(a.as_str()).ok()).collect();
        let argv: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
        let mut file = CXUnsavedFile {
            Filename: name.as_ptr(),
            Contents: source.as_ptr().cast(),
            Length: source.len() as _,
        };
        // SAFETY: every pointer outlives the call; `Unit` frees both handles.
        let unit = unsafe {
            let index = clang_createIndex(0, 0);
            let tu = clang_parseTranslationUnit(
                index,
                name.as_ptr(),
                argv.as_ptr(),
                argv.len() as i32,
                &mut file,
                1,
                CXTranslationUnit_SkipFunctionBodies | CXTranslationUnit_ForSerialization,
            );
            Unit { index, tu }
        };
        if unit.tu.is_null() {
            return Err("libclang could not parse the Qt headers".into());
        }
        let errors = unit.errors();
        if errors.is_empty() {
            Ok(unit)
        } else {
            Err(errors.join("\n"))
        }
    }

    /// Writes a precompiled header for `-include-pch`.
    pub fn save(&self, path: &str) -> Result<(), String> {
        let c_path = CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: the translation unit is alive and the path is NUL-terminated.
        let rc = unsafe { clang_saveTranslationUnit(self.tu, c_path.as_ptr(), CXSaveTranslationUnit_None) };
        if rc == CXSaveError_None {
            Ok(())
        } else {
            Err(format!("cannot write {path} (libclang error {rc})"))
        }
    }

    fn errors(&self) -> Vec<String> {
        // SAFETY: the translation unit is alive for the whole loop.
        unsafe {
            (0..clang_getNumDiagnostics(self.tu))
                .filter_map(|i| {
                    let d = clang_getDiagnostic(self.tu, i);
                    let message = (clang_getDiagnosticSeverity(d) >= CXDiagnostic_Error)
                        .then(|| text(clang_formatDiagnostic(d, clang_defaultDiagnosticDisplayOptions())));
                    clang_disposeDiagnostic(d);
                    message
                })
                .collect()
        }
    }

    pub fn root(&self) -> Cursor {
        // SAFETY: the translation unit is alive.
        Cursor(unsafe { clang_getTranslationUnitCursor(self.tu) })
    }

    /// Source tokens of a cursor.
    pub fn tokens(&self, c: Cursor) -> Vec<String> {
        // SAFETY: the token array is disposed after its last use.
        unsafe {
            let mut tokens = ptr::null_mut();
            let mut n: c_uint = 0;
            clang_tokenize(self.tu, clang_getCursorExtent(c.0), &mut tokens, &mut n);
            let out = (0..n as usize)
                .map(|i| text(clang_getTokenSpelling(self.tu, *tokens.add(i))))
                .collect();
            clang_disposeTokens(self.tu, tokens, n);
            out
        }
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // SAFETY: created in `parse`, dropped once.
        unsafe {
            if !self.tu.is_null() {
                clang_disposeTranslationUnit(self.tu);
            }
            clang_disposeIndex(self.index);
        }
    }
}

extern "C" fn push_child(c: CXCursor, _parent: CXCursor, data: CXClientData) -> CXChildVisitResult {
    // SAFETY: `data` is the vector passed by `children`, alive during the visit.
    unsafe { (*data.cast::<Vec<Cursor>>()).push(Cursor(c)) };
    CXChildVisit_Continue
}

// SAFETY (all calls below): cursors and types are plain values that stay valid
// while their `Unit` lives, and every caller keeps it alive.
impl Cursor {
    pub fn children(self) -> Vec<Cursor> {
        let mut out: Vec<Cursor> = Vec::new();
        unsafe { clang_visitChildren(self.0, push_child, ptr::addr_of_mut!(out).cast()) };
        out
    }

    pub fn kind(self) -> CXCursorKind {
        self.0.kind
    }

    pub fn name(self) -> String {
        text(unsafe { clang_getCursorSpelling(self.0) })
    }

    /// `name(parameter types)`.
    pub fn signature(self) -> String {
        text(unsafe { clang_getCursorDisplayName(self.0) })
    }

    pub fn file(self) -> String {
        unsafe {
            let mut file = ptr::null_mut();
            let location = clang_getCursorLocation(self.0);
            clang_getExpansionLocation(location, &mut file, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            if file.is_null() {
                String::new()
            } else {
                text(clang_getFileName(file))
            }
        }
    }

    pub fn is_definition(self) -> bool {
        unsafe { clang_isCursorDefinition(self.0) != 0 }
    }

    pub fn parent(self) -> Cursor {
        Cursor(unsafe { clang_getCursorSemanticParent(self.0) })
    }

    pub fn ty(self) -> Type {
        Type(unsafe { clang_getCursorType(self.0) })
    }

    pub fn result(self) -> Type {
        Type(unsafe { clang_getCursorResultType(self.0) })
    }

    pub fn params(self) -> Vec<Cursor> {
        let n = unsafe { clang_Cursor_getNumArguments(self.0) };
        (0..n.max(0) as c_uint)
            .map(|i| Cursor(unsafe { clang_Cursor_getArgument(self.0, i) }))
            .collect()
    }

    pub fn is_public(self) -> bool {
        // Declarations at namespace scope have no access specifier.
        unsafe {
            matches!(
                clang_getCXXAccessSpecifier(self.0),
                CX_CXXPublic | CX_CXXInvalidAccessSpecifier
            )
        }
    }

    pub fn is_protected(self) -> bool {
        unsafe { clang_getCXXAccessSpecifier(self.0) == CX_CXXProtected }
    }

    pub fn is_static(self) -> bool {
        unsafe { clang_CXXMethod_isStatic(self.0) != 0 }
    }

    pub fn is_const(self) -> bool {
        unsafe { clang_CXXMethod_isConst(self.0) != 0 }
    }

    pub fn is_virtual(self) -> bool {
        unsafe { clang_CXXMethod_isVirtual(self.0) != 0 }
    }

    pub fn is_pure(self) -> bool {
        unsafe { clang_CXXMethod_isPureVirtual(self.0) != 0 }
    }

    /// `= delete`. The question for methods does not know free functions, whose
    /// deletion is an availability.
    pub fn is_deleted(self) -> bool {
        unsafe {
            clang_CXXMethod_isDeleted(self.0) != 0 || clang_getCursorAvailability(self.0) == CXAvailability_NotAvailable
        }
    }

    pub fn is_explicit(self) -> bool {
        unsafe { clang_CXXMethod_isExplicit(self.0) != 0 }
    }

    pub fn is_copy_or_move(self) -> bool {
        unsafe {
            clang_CXXConstructor_isCopyConstructor(self.0) != 0 || clang_CXXConstructor_isMoveConstructor(self.0) != 0
        }
    }

    pub fn is_copy_constructor(self) -> bool {
        unsafe { clang_CXXConstructor_isCopyConstructor(self.0) != 0 }
    }

    pub fn is_variadic(self) -> bool {
        unsafe { clang_Cursor_isVariadic(self.0) != 0 }
    }

    pub fn is_deprecated(self) -> bool {
        unsafe { clang_getCursorAvailability(self.0) != CXAvailability_Available }
    }

    /// `template <> class QFoo<int>`: a definition without a name of its own.
    pub fn is_specialization(self) -> bool {
        unsafe { clang_Cursor_isNull(clang_getSpecializedCursorTemplate(self.0)) == 0 }
    }

    pub fn is_scoped_enum(self) -> bool {
        unsafe { clang_EnumDecl_isScoped(self.0) != 0 }
    }

    pub fn enum_value(self) -> i64 {
        unsafe { clang_getEnumConstantDeclValue(self.0) }
    }

    /// Declarations a `using Base::name;` brings in.
    pub fn overloads(self) -> Vec<Cursor> {
        let n = unsafe { clang_getNumOverloadedDecls(self.0) };
        (0..n)
            .map(|i| Cursor(unsafe { clang_getOverloadedDecl(self.0, i) }))
            .collect()
    }

    pub fn has_annotation(self, name: &str) -> bool {
        self.children()
            .iter()
            .any(|c| c.kind() == CXCursor_AnnotateAttr && c.name() == name)
    }

    /// `A::B::c`, without inline namespaces or the global scope.
    pub fn qualified(self) -> String {
        let mut parts = vec![self.name()];
        let mut at = self.parent();
        while matches!(
            at.kind(),
            CXCursor_Namespace | CXCursor_ClassDecl | CXCursor_StructDecl | CXCursor_ClassTemplate | CXCursor_UnionDecl
        ) {
            parts.push(at.name());
            at = at.parent();
        }
        parts.reverse();
        parts.join("::")
    }
}

impl Type {
    pub fn kind(self) -> CXTypeKind {
        self.0.kind
    }

    pub fn canonical(self) -> Type {
        Type(unsafe { clang_getCanonicalType(self.0) })
    }

    pub fn pointee(self) -> Type {
        Type(unsafe { clang_getPointeeType(self.0) })
    }

    pub fn is_const(self) -> bool {
        unsafe { clang_isConstQualifiedType(self.0) != 0 }
    }

    pub fn declaration(self) -> Cursor {
        Cursor(unsafe { clang_getTypeDeclaration(self.0) })
    }

    pub fn spelling(self) -> String {
        text(unsafe { clang_getTypeSpelling(self.0) })
    }

    pub fn template_args(self) -> Vec<Type> {
        let n = unsafe { clang_Type_getNumTemplateArguments(self.0) };
        (0..n.max(0) as c_uint)
            .map(|i| Type(unsafe { clang_Type_getTemplateArgumentAsType(self.0, i) }))
            .collect()
    }
}
