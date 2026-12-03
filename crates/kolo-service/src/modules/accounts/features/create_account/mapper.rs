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
        currency: account.currency,
        is_system: account.is_system,
        parent_account_id: account.parent_account_id,
        metadata_json: account.metadata_json,
        allow_negative_balance: account.allow_negative_balance,
        allow_contra_normal_posting: account.allow_contra_normal_posting,
        minimum_balance: account.minimum_balance,
        created_at: account.created_at,
    }
}
