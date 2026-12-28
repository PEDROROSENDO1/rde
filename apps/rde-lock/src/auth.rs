//! Autenticação do bloqueador via PAM (`libpam`).
//!
//! O `rde-lock` roda como o próprio usuário da sessão; a senha é conversada
//! diretamente com o PAM, sem passar por linha de comando nem por arquivos.
//! O serviço usado é `rde-lock` quando o instalador criou
//! `/etc/pam.d/rde-lock`, com fallback para `login`/`system-auth`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use zeroize::Zeroizing;

const PAM_SUCCESS: c_int = 0;
const PAM_AUTH_ERR: c_int = 7;
const PAM_CRED_INSUFFICIENT: c_int = 8;
const PAM_MAXTRIES: c_int = 11;

const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;
const PAM_CONV_ERR: c_int = 19;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *const c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConversation {
    conv: Option<
        extern "C" fn(
            c_int,
            *const *const PamMessage,
            *mut *mut PamResponse,
            *mut c_void,
        ) -> c_int,
    >,
    appdata_ptr: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service_name: *const c_char,
        user: *const c_char,
        pam_conversation: *const PamConversation,
        pamh: *mut *mut c_void,
    ) -> c_int;
    fn pam_end(pamh: *mut c_void, pam_status: c_int) -> c_int;
    fn pam_authenticate(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_strerror(pamh: *mut c_void, errnum: c_int) -> *const c_char;
}

struct ConversationData {
    /// Senha terminada em NUL; zerada ao sair.
    password: Zeroizing<Vec<u8>>,
}

extern "C" fn conversation(
    num_msg: c_int,
    msg: *const *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }
    // SAFETY: o chamador (libpam) garante que `appdata_ptr` aponta para o
    // `ConversationData` vivo durante toda a chamada de `pam_authenticate`.
    let data = unsafe { &*(appdata_ptr as *const ConversationData) };
    let count = num_msg as usize;
    // SAFETY: calloc inicializa a resposta inteira e a liberação fica a cargo
    // da libpam (que usa free()).
    let responses = unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse };
    if responses.is_null() {
        return PAM_CONV_ERR;
    }

    for index in 0..count {
        // SAFETY: `num_msg` e o array `msg` são fornecidos válidos pela libpam.
        let message_ptr = unsafe { *msg.add(index) };
        if message_ptr.is_null() {
            unsafe {
                for prev in 0..index {
                    let response = (*responses.add(prev)).resp as *mut c_void;
                    if !response.is_null() {
                        libc::free(response);
                    }
                }
                libc::free(responses as *mut c_void);
            }
            return PAM_CONV_ERR;
        }
        // SAFETY: ponteiro validado acima.
        let style = unsafe { (*message_ptr).msg_style };
        let answer = match style {
            PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON => {
                // A libpam libera cada resposta com free().
                let buffer = unsafe { libc::malloc(data.password.len()) } as *mut u8;
                if buffer.is_null() {
                    unsafe {
                        for prev in 0..index {
                            let response = (*responses.add(prev)).resp as *mut c_void;
                            if !response.is_null() {
                                libc::free(response);
                            }
                        }
                        libc::free(responses as *mut c_void);
                    }
                    return PAM_CONV_ERR;
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        data.password.as_ptr(),
                        buffer,
                        data.password.len(),
                    );
                }
                buffer as *const c_char
            }
            PAM_ERROR_MSG | PAM_TEXT_INFO => std::ptr::null(),
            _ => {
                unsafe {
                    for prev in 0..index {
                        let response = (*responses.add(prev)).resp as *mut c_void;
                        if !response.is_null() {
                            libc::free(response);
                        }
                    }
                    libc::free(responses as *mut c_void);
                }
                return PAM_CONV_ERR;
            }
        };
        // SAFETY: `index < count` e `responses` tem `count` entradas.
        unsafe {
            (*responses.add(index)).resp = answer;
            (*responses.add(index)).resp_retcode = 0;
        }
    }

    // SAFETY: `resp` foi validado no início.
    unsafe {
        *resp = responses;
    }
    PAM_SUCCESS
}

fn pam_service_exists(name: &str) -> bool {
    Path::new(&format!("/etc/pam.d/{name}")).is_file()
}

fn choose_service_with(
    env_service: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> String {
    if let Some(service) = env_service.map(str::trim).filter(|service| {
        !service.is_empty()
            && service
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    }) {
        return service.to_string();
    }
    for candidate in ["rde-lock", "login", "system-auth", "system-local-login", "other"] {
        if exists(candidate) {
            return candidate.to_string();
        }
    }
    "login".to_string()
}

fn select_service() -> String {
    let env_service = std::env::var("RDE_LOCK_PAM_SERVICE").ok();
    choose_service_with(env_service.as_deref(), pam_service_exists)
}

fn pam_error_message(pamh: *mut c_void, status: c_int) -> String {
    // SAFETY: `pam_strerror` devolve uma string estática válida para leitura.
    unsafe {
        let ptr = pam_strerror(pamh, status);
        if ptr.is_null() {
            return format!("erro PAM {status}");
        }
        CStr::from_ptr(ptr).to_string_lossy().trim().to_string()
    }
}

/// Autentica `username` com `password` via PAM. Roda bloqueando; o chamador
/// deve executar em uma thread/task fora do loop de eventos da UI.
pub fn authenticate(username: &str, password: &str) -> Result<(), String> {
    let username = username.trim();
    if username.is_empty() {
        return Err("Usuário inválido para autenticação.".to_string());
    }
    let service = select_service();
    let service_c = CString::new(service.as_str())
        .map_err(|_| "Nome de serviço PAM inválido.".to_string())?;
    let user_c = CString::new(username)
        .map_err(|_| "Nome de usuário inválido para autenticação.".to_string())?;

    // Um byte NUL extra para a resposta C esperada pelo PAM.
    let mut password_bytes = Vec::with_capacity(password.len() + 1);
    password_bytes.extend_from_slice(password.as_bytes());
    password_bytes.push(0);
    let mut conversation_data = ConversationData {
        password: Zeroizing::new(password_bytes),
    };
    let conversation = PamConversation {
        conv: Some(conversation),
        appdata_ptr: (&mut conversation_data as *mut ConversationData) as *mut c_void,
    };

    let mut pamh: *mut c_void = std::ptr::null_mut();
    // SAFETY: todos os ponteiros passados são válidos durante a chamada; o
    // callback de conversa aponta para `conversation_data`, que vive até o
    // `pam_end` abaixo.
    let mut status = unsafe { pam_start(service_c.as_ptr(), user_c.as_ptr(), &conversation, &mut pamh) };
    if status != PAM_SUCCESS {
        let detail = if pamh.is_null() {
            format!("erro PAM {status}")
        } else {
            let text = pam_error_message(pamh, status);
            unsafe {
                pam_end(pamh, status);
            }
            text
        };
        return Err(format!("Não foi possível iniciar a autenticação: {detail}"));
    }

    // SAFETY: `pamh` foi inicializado por `pam_start` com sucesso.
    status = unsafe { pam_authenticate(pamh, 0) };
    let mut account_check = false;
    if status == PAM_SUCCESS {
        // Respeita bloqueio/expiração da conta configurados no PAM.
        status = unsafe { pam_acct_mgmt(pamh, 0) };
        account_check = status != PAM_SUCCESS;
    }
    let message = if status == PAM_SUCCESS {
        String::new()
    } else {
        pam_error_message(pamh, status)
    };
    // SAFETY: `pamh` é um handle PAM válido; encerra a sessão PAM antes de
    // retornar e libera a conversa.
    unsafe {
        pam_end(pamh, status);
    }
    drop(conversation_data);

    if status == PAM_SUCCESS {
        return Ok(());
    }
    if account_check {
        if message.is_empty() {
            Err(format!("Conta sem permissão para desbloquear (PAM {status})."))
        } else {
            Err(format!("Conta sem permissão para desbloquear: {message}"))
        }
    } else if matches!(status, PAM_AUTH_ERR | PAM_CRED_INSUFFICIENT | PAM_MAXTRIES) {
        Err("Senha incorreta.".to_string())
    } else if message.is_empty() {
        Err(format!("Falha na autenticação (PAM {status})."))
    } else {
        Err(format!("Falha na autenticação: {message}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_explicit_env_service_and_validates_name() {
        let exists = |name: &str| name == "login";
        assert_eq!(choose_service_with(Some("rde-lock"), exists), "rde-lock");
        assert_eq!(choose_service_with(Some("  custom_1 "), exists), "custom_1");
        // Nome inválido (caminho/barra) cai para a lista de serviços.
        assert_eq!(choose_service_with(Some("../evil"), exists), "login");
        assert_eq!(choose_service_with(Some(""), exists), "login");
    }

    #[test]
    fn prefers_rde_lock_then_login_then_system_auth() {
        assert_eq!(
            choose_service_with(None, |name| matches!(name, "rde-lock" | "login")),
            "rde-lock"
        );
        assert_eq!(
            choose_service_with(None, |name| matches!(name, "login" | "system-auth")),
            "login"
        );
        assert_eq!(
            choose_service_with(None, |name| name == "system-auth"),
            "system-auth"
        );
        assert_eq!(choose_service_with(None, |_| false), "login");
    }
}
