<?php
declare(strict_types=1);

/** Solo user|admin. El cliente nunca puede autoasignarse admin. */
function dino_normalize_rol(mixed $value): string
{
    $rol = strtolower(trim((string)$value));
    return $rol === 'admin' ? 'admin' : 'user';
}
