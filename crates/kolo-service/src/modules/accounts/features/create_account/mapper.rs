use kolo_core::records::Account;

use super::handler::CreateAccountResponse;

/// Maps the stored account row to the action response.
pub fn to_response(account: Account) -> CreateAccountResponse {
    CreateAccountResponse {
        id: account.id,
        organisation_id: account.organisation_id,
        code: account.code,
        name: account.name,
        account_type: account.account_type,
        is_system: account.is_system,
        created_at: account.created_at,
    }
}
