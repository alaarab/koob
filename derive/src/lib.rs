//! Describe the visible fields of a Rust record for a borrowed slice.
use proc_macro::TokenStream;
use quote::quote;
use syn::{ext::IdentExt, parse_macro_input, punctuated::Punctuated, Data, DeriveInput, Error, Fields, Ident, Meta, Token};

/// Expose scalar fields in declaration order. Mark host-only fields with `#[row(skip)]`.
#[proc_macro_derive(Row, attributes(row))]
pub fn row(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput)).unwrap_or_else(Error::into_compile_error).into()
}

fn expand(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let ident = &input.ident;
    let name = ident.unraw().to_string();
    let Data::Struct(data) = &input.data else {
        return Err(Error::new_spanned(ident, "Row needs a struct"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(Error::new_spanned(ident, "Row needs named fields"));
    };
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(input.generics, "Row needs a concrete struct without parameters"));
    }
    for attr in &input.attrs {
        if attr.path().is_ident("row") {
            return Err(Error::new_spanned(attr, "use #[row(skip)] on a field"));
        }
        if attr.path().is_ident("repr") {
            let repr = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
            if repr.iter().any(|m| m.path().is_ident("packed")) {
                return Err(Error::new_spanned(attr, "Row needs aligned fields"));
            }
        }
    }
    let mut visible = Vec::new();
    for field in &fields.named {
        let mut skip = false;
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("row")) {
            if skip || attr.parse_args::<Ident>()? != "skip" {
                return Err(Error::new_spanned(attr, "expected one #[row(skip)]"));
            }
            skip = true;
        }
        if skip {
            continue;
        }
        let key = field.ident.as_ref().unwrap();
        let label = key.unraw().to_string();
        visible.push(quote! {
            describe(#label, __row_core::mem::offset_of!(Self, #key), |s: &Self| __row_core::ptr::from_ref(&s.#key))
        });
    }
    if visible.is_empty() {
        return Err(Error::new_spanned(ident, "Row needs at least one visible field"));
    }

    // Infer T from the field itself. Repeating its type here could run a type
    // macro a second time and get a different width. The closure is never run.
    Ok(quote! {
        #[automatically_derived]
        unsafe impl ::koob::Row for #ident {
            const NAME: &'static str = #name;
            const FIELDS: &'static [::koob::RowField] = {
                extern crate core as __row_core;
                const fn describe<S, T: ::koob::RowScalar>(
                    name: &'static str, offset: usize, _: fn(&S) -> *const T,
                ) -> ::koob::RowField {
                    ::koob::RowField { name, offset, kind: T::KIND }
                }
                &[#(#visible),*]
            };
        }
    })
}
