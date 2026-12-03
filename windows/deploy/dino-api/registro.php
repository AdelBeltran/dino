<?php
/**
 * API Dino — registro de usuario.
 * POST https://ia.softwcloud.com/dino/api/registro.php
 * JSON: { "nombre": "...", "telefono": "...", "correo": "...", "pcId": "..." }
 * Opcional: "origen": "git". Solo se guarda si llega exactamente esa palabra.
 */
declare(strict_types=1);

require_once __DIR__ . '/_actualizacion_lib.php';

header('Content-Type: application/json; charset=utf-8');
header('X-Content-Type-Options: nosniff');
header('Access-Control-Allow-Origin: *');
header('Access-Control-Allow-Methods: POST, OPTIONS');
header('Access-Control-Allow-Headers: Content-Type');
header('Access-Control-Max-Age: 86400');

if ($_SERVER['REQUEST_METHOD'] === 'OPTIONS') {
    http_response_code(204);
    exit;
}

if ($_SERVER['REQUEST_METHOD'] !== 'POST') {
    http_response_code(405);
    echo json_encode(['ok' => false, 'error' => 'Solo POST'], JSON_UNESCAPED_UNICODE);
    exit;
}

$raw = file_get_contents('php://input') ?: '';
$data = json_decode($raw, true);
if (!is_array($data)) {
    http_response_code(400);
    echo json_encode(['ok' => false, 'error' => 'JSON inválido'], JSON_UNESCAPED_UNICODE);
    exit;
}

$nombre = trim((string)($data['nombre'] ?? ''));
$telefono = preg_replace('/\s+/', '', (string)($data['telefono'] ?? '')) ?? '';
$correo = strtolower(trim((string)($data['correo'] ?? '')));
$pcId = trim((string)($data['pcId'] ?? $data['pc_id'] ?? ''));
$pcId = preg_replace('/[\x00-\x1F\x7F]/', '', $pcId) ?? '';
$pcId = substr($pcId, 0, 128);
$versionCliente = substr(trim((string)($data['version'] ?? $data['versionCliente'] ?? '')), 0, 32);
$origen = strtolower(trim((string)($data['origen'] ?? '')));
$origen = $origen === 'git' ? 'git' : '';

if (mb_strlen($nombre) < 2 || mb_strlen($nombre) > 120) {
    http_response_code(422);
    echo json_encode(['ok' => false, 'error' => 'Nombre inválido'], JSON_UNESCAPED_UNICODE);
    exit;
}
if ($telefono === '' || !preg_match('/^\+?[0-9]{7,18}$/', $telefono)) {
    http_response_code(422);
    echo json_encode(['ok' => false, 'error' => 'Teléfono inválido'], JSON_UNESCAPED_UNICODE);
    exit;
}
if ($correo === '' || !filter_var($correo, FILTER_VALIDATE_EMAIL) || strlen($correo) > 180) {
    http_response_code(422);
    echo json_encode(['ok' => false, 'error' => 'Correo inválido'], JSON_UNESCAPED_UNICODE);
    exit;
}
if ($pcId === '' || !preg_match('/^[A-Za-z0-9\-_.\/:# ]{4,128}$/', $pcId)) {
    http_response_code(422);
    echo json_encode(['ok' => false, 'error' => 'ID de PC inválido'], JSON_UNESCAPED_UNICODE);
    exit;
}

$dir = __DIR__ . '/data';
$file = $dir . '/registros.json';
if (!is_dir($dir) && !mkdir($dir, 0750, true) && !is_dir($dir)) {
    http_response_code(500);
    echo json_encode(['ok' => false, 'error' => 'No pude crear almacenamiento'], JSON_UNESCAPED_UNICODE);
    exit;
}

$tz = new DateTimeZone('America/Bogota');
$now = (new DateTimeImmutable('now', $tz))->format('Y-m-d H:i:s');
$ip = $_SERVER['REMOTE_ADDR'] ?? '';

$fh = fopen($file, 'c+');
if ($fh === false) {
    http_response_code(500);
    echo json_encode(['ok' => false, 'error' => 'No pude abrir el archivo'], JSON_UNESCAPED_UNICODE);
    exit;
}

$entry = null;
$updated = false;

try {
    if (!flock($fh, LOCK_EX)) {
        throw new RuntimeException('lock');
    }
    $size = filesize($file);
    $existing = [];
    if ($size !== false && $size > 0) {
        $text = fread($fh, $size);
        $parsed = json_decode($text ?: '[]', true);
        if (is_array($parsed)) {
            $existing = $parsed;
        }
    }

    // Mismo PC (reinstalación): actualiza datos y conserva id + fechaRegistro.
    foreach ($existing as $index => $row) {
        if (!is_array($row)) {
            continue;
        }
        $rowPc = trim((string)($row['pcId'] ?? ''));
        if ($rowPc === '' || strcasecmp($rowPc, $pcId) !== 0) {
            continue;
        }

        $fechaRegistro = trim((string)($row['fechaRegistro'] ?? ''));
        if ($fechaRegistro === '') {
            $legacy = (string)($row['fechaHora'] ?? $row['at'] ?? '');
            if ($legacy === '' && !empty($row['fecha'])) {
                $legacy = trim((string)$row['fecha'] . ' ' . (string)($row['hora'] ?? '00:00:00'));
            }
            if ($legacy !== '') {
                try {
                    $fechaRegistro = (new DateTimeImmutable($legacy))->setTimezone($tz)->format('Y-m-d H:i:s');
                } catch (Throwable $e) {
                    $fechaRegistro = $now;
                }
            } else {
                $fechaRegistro = $now;
            }
        }

        $id = trim((string)($row['id'] ?? ''));
        if ($id === '') {
            $id = bin2hex(random_bytes(8));
        }

        $entry = [
            'id' => $id,
            'nombre' => $nombre,
            'telefono' => $telefono,
            'correo' => $correo,
            'pcId' => $pcId,
            'rol' => dino_normalize_rol($row['rol'] ?? 'user'),
            'fechaRegistro' => $fechaRegistro,
            'ultimaActualizacion' => $now,
            'ip' => $ip,
        ];
        if ($versionCliente !== '') {
            $entry['versionCliente'] = $versionCliente;
        } elseif (!empty($row['versionCliente'])) {
            $entry['versionCliente'] = substr(trim((string)$row['versionCliente']), 0, 32);
        }
        if ($origen === 'git') {
            $entry['origen'] = 'git';
        }
        $existing[$index] = $entry;
        $updated = true;
        break;
    }

    if (!$updated) {
        $entry = [
            'id' => bin2hex(random_bytes(8)),
            'nombre' => $nombre,
            'telefono' => $telefono,
            'correo' => $correo,
            'pcId' => $pcId,
            'rol' => 'user',
            'fechaRegistro' => $now,
            'ultimaActualizacion' => $now,
            'ip' => $ip,
        ];
        if ($versionCliente !== '') {
            $entry['versionCliente'] = $versionCliente;
        }
        if ($origen === 'git') {
            $entry['origen'] = 'git';
        }
        $existing[] = $entry;
    }

    ftruncate($fh, 0);
    rewind($fh);
    fwrite($fh, json_encode(array_values($existing), JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT) . "\n");
    fflush($fh);
    flock($fh, LOCK_UN);
} catch (Throwable $e) {
    flock($fh, LOCK_UN);
    fclose($fh);
    http_response_code(500);
    echo json_encode(['ok' => false, 'error' => 'No pude guardar'], JSON_UNESCAPED_UNICODE);
    exit;
}
fclose($fh);

echo json_encode([
    'ok' => true,
    'id' => $entry['id'] ?? '',
    'rol' => dino_normalize_rol($entry['rol'] ?? 'user'),
    'actualizado' => $updated,
], JSON_UNESCAPED_UNICODE);
