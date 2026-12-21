use std::path::Path;

pub type PrepareOverlay = fn(&Path, &str) -> String;

/// Single source of truth for all Box3D C overlays, shared by `build.rs` and `tests/overlay.rs`.
pub const OVERLAYS: &[(&str, PrepareOverlay)] = &[
    ("body.c", prepare_body_c),
    ("distance.c", prepare_distance_c),
    ("height_field.c", prepare_height_field_c),
    ("hull.c", prepare_hull_c),
    ("joint.c", prepare_joint_c),
    ("mesh.c", prepare_mesh_c),
    ("motor_joint.c", prepare_motor_joint_c),
    ("prismatic_joint.c", prepare_prismatic_joint_c),
    ("recording.c", prepare_recording_c),
    ("replay.c", prepare_replay_c),
    ("sensor.c", prepare_sensor_c),
    ("solver.c", prepare_solver_c),
    ("solver.h", prepare_solver_h),
    ("timer.c", prepare_timer_c),
    ("world_snapshot.c", prepare_world_snapshot_c),
];

/// Return `None` only for a recognized upstream fix. Check every edit against
/// the original text so one edit cannot hide a missing or duplicate match.
pub fn patch_c_source(
    original: &Path,
    source: &str,
    already_patched: &[&str],
    replacements: &[(&str, &str)],
) -> Option<String> {
    let mut source = source.replace("\r\n", "\n");
    if !already_patched.is_empty() && already_patched.iter().all(|marker| source.contains(marker)) {
        return None;
    }

    let mut edits = Vec::new();
    for &(needle, replacement) in replacements {
        let matches: Vec<_> = source.match_indices(needle).collect();
        let count = matches.len();
        assert_eq!(
            count,
            1,
            "{}: expected exactly one occurrence of {needle:?}, found {count}",
            original.display()
        );
        let start = matches[0].0;
        edits.push((start, start + needle.len(), replacement));
    }
    edits.sort_unstable_by_key(|edit| edit.0);
    for (start, end, replacement) in edits.into_iter().rev() {
        source.replace_range(start..end, &replacement.replace("\r\n", "\n"));
    }
    Some(source)
}

/// Reject degenerate or overflowing hull mass properties cleanly instead of asserting.
pub fn prepare_hull_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                "#include <stddef.h>",
                "#include <stddef.h>\n#include <math.h>",
            ),
            (
                r#"	B3_VALIDATE( volume > 0.0f );

	b3Vec3 localCenter = volume > 0.0f ? b3MulSV( 0.25f / volume, center ) : b3Vec3_zero;
	center = b3Add( localCenter, origin );

	float radius = FLT_MAX;
	for ( int faceIndex = 0; faceIndex < faceCount; ++faceIndex )
	{
		b3Plane plane = planes[faceIndex];
		float distance = b3PlaneSeparation( plane, center );
		B3_VALIDATE( distance < 0.0f );

		radius = b3MinFloat( radius, -distance );
	}

	B3_VALIDATE( 0.0f < radius && radius < FLT_MAX );"#,
                r#"	if ( !( volume > 0.0f ) || !isfinite( volume ) )
	{
		return false;
	}

	b3Vec3 localCenter = b3MulSV( 0.25f / volume, center );
	center = b3Add( localCenter, origin );
	if ( !b3IsValidVec3( center ) )
	{
		return false;
	}

	float radius = FLT_MAX;
	for ( int faceIndex = 0; faceIndex < faceCount; ++faceIndex )
	{
		b3Plane plane = planes[faceIndex];
		float distance = b3PlaneSeparation( plane, center );
		if ( !( distance < 0.0f ) || !isfinite( distance ) )
		{
			return false;
		}

		radius = b3MinFloat( radius, -distance );
	}

	if ( !( 0.0f < radius && radius < FLT_MAX ) )
	{
		return false;
	}"#,
            ),
            (
                r#"	if ( mass <= 0.0f )
	{
		return false;
	}"#,
                r#"	if ( !( mass > 0.0f ) || !isfinite( mass ) || !( area > 0.0f ) || !isfinite( area ) ||
		 !b3IsValidVec3( centralInertia.cx ) || !b3IsValidVec3( centralInertia.cy ) || !b3IsValidVec3( centralInertia.cz ) )
	{
		return false;
	}"#,
            ),
        ],
    )
    .unwrap()
}

/// Widen `b3SolverBlock.count` beyond 16 bits, provide a shared overflow/underflow-safe
/// `b3ClampSpeedSafe` helper across solver/body/joints, and compute `b3MakeSoft` in double
/// precision so extreme finite spring frequencies approach the rigid limit without NaN.
pub fn prepare_solver_h(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                "#include <stdint.h>",
                "#include <float.h>\n#include <math.h>\n#include <stdint.h>",
            ),
            (
                r#"typedef struct b3SolverBlock
{
	int startIndex;
	uint16_t count;
	// b3SolverBlockType
	uint8_t blockType;
	uint8_t colorIndex;
} b3SolverBlock;"#,
                r#"typedef struct b3SolverBlock
{
	int startIndex;
	int count;
	// b3SolverBlockType
	uint8_t blockType;
	uint8_t colorIndex;
} b3SolverBlock;"#,
            ),
            (
                r#"static inline b3Softness b3MakeSoft( float hertz, float zeta, float h )
{
	if ( hertz == 0.0f )
	{
		return B3_LITERAL( b3Softness ){
			.biasRate = 0.0f,
			.massScale = 0.0f,
			.impulseScale = 0.0f,
		};
	}

	float omega = 2.0f * B3_PI * hertz;
	float a1 = 2.0f * zeta + h * omega;
	float a2 = h * omega * a1;
	float a3 = 1.0f / ( 1.0f + a2 );

	// bias = w / (2 * z + hw)
	// massScale = hw * (2 * z + hw) / (1 + hw * (2 * z + hw))
	// impulseScale = 1 / (1 + hw * (2 * z + hw))

	// If z == 0
	// bias = 1/h
	// massScale = hw^2 / (1 + hw^2)
	// impulseScale = 1 / (1 + hw^2)

	// w -> inf
	// bias = 1/h
	// massScale = 1
	// impulseScale = 0

	// if w = pi / 4  * inv_h
	// massScale = (pi/4)^2 / (1 + (pi/4)^2) = pi^2 / (16 + pi^2) ~= 0.38
	// impulseScale = 1 / (1 + (pi/4)^2) = 16 / (16 + pi^2) ~= 0.62

	// In all cases:
	// massScale + impulseScale == 1

	return ( b3Softness ){
		.biasRate = omega / a1,
		.massScale = a2 * a3,
		.impulseScale = a3,
	};
}"#,
                r#"static inline b3Vec3 b3ClampSpeedSafe( b3Vec3 v, float maxSpeed, bool* capped )
{
	if ( !( maxSpeed > 0.0f ) )
	{
		if ( v.x != 0.0f || v.y != 0.0f || v.z != 0.0f || !b3IsValidVec3( v ) )
		{
			*capped = true;
		}
		return b3Vec3_zero;
	}
	float safeLimit = isfinite( maxSpeed ) ? maxSpeed : FLT_MAX;
	if ( b3IsValidVec3( v ) )
	{
		double vx = (double)v.x;
		double vy = (double)v.y;
		double vz = (double)v.z;
		double trueLen = sqrt( vx * vx + vy * vy + vz * vz );
		if ( trueLen <= (double)maxSpeed )
		{
			return v;
		}
		*capped = true;
		double scale = (double)safeLimit / trueLen;
		return (b3Vec3){ (float)( vx * scale ), (float)( vy * scale ), (float)( vz * scale ) };
	}
	b3Vec3 dir = v;
	if ( isinf( dir.x ) || isinf( dir.y ) || isinf( dir.z ) )
	{
		dir.x = isinf( dir.x ) ? ( dir.x > 0.0f ? 1.0f : -1.0f ) : 0.0f;
		dir.y = isinf( dir.y ) ? ( dir.y > 0.0f ? 1.0f : -1.0f ) : 0.0f;
		dir.z = isinf( dir.z ) ? ( dir.z > 0.0f ? 1.0f : -1.0f ) : 0.0f;
	}
	else
	{
		*capped = true;
		return b3Vec3_zero;
	}
	*capped = true;
	double invLen = 1.0 / sqrt( (double)dir.x * (double)dir.x + (double)dir.y * (double)dir.y + (double)dir.z * (double)dir.z );
	double scale = (double)safeLimit * invLen;
	return (b3Vec3){ (float)( (double)dir.x * scale ), (float)( (double)dir.y * scale ), (float)( (double)dir.z * scale ) };
}

static inline b3Softness b3MakeSoft( float hertz, float zeta, float h )
{
	if ( !( hertz > 0.0f ) || !( h > 0.0f ) || !isfinite( hertz ) || !isfinite( zeta ) || !isfinite( h ) )
	{
		return B3_LITERAL( b3Softness ){
			.biasRate = 0.0f,
			.massScale = 0.0f,
			.impulseScale = 0.0f,
		};
	}

	double hd = (double)h;
	double zd = zeta > 0.0f ? (double)zeta : 0.0;
	double omega = 2.0 * (double)B3_PI * (double)hertz;
	double hw = hd * omega;
	double a1 = 2.0 * zd + hw;
	double a2 = hw * a1;
	double bias = omega / a1;
	double a3 = 1.0 / ( 1.0 + a2 );
	double massScale = a2 * a3;
	if ( !isfinite( bias ) || bias > (double)FLT_MAX )
	{
		bias = (double)FLT_MAX;
	}

	return ( b3Softness ){
		.biasRate = (float)bias,
		.massScale = (float)massScale,
		.impulseScale = (float)a3,
	};
}"#,
            ),
        ],
    )
    .unwrap()
}

/// Guard optional pre-solve callbacks, sensor TOI hit states, CCD world AABB / TOI atomic
/// pose+inertia+velocity commits, large-world block counts, and rotation/proxy overflow safety.
pub fn prepare_solver_c(original: &Path, source: &str) -> String {
    const SAFE_SOLVER_HELPERS: &str = r#"#include <math.h>

static b3Quat b3IntegrateRotationSafe( b3Quat q1, b3Vec3 deltaRotation )
{
	double q1x = (double)q1.v.x, q1y = (double)q1.v.y, q1z = (double)q1.v.z, q1s = (double)q1.s;
	double dx = 0.5 * (double)deltaRotation.x;
	double dy = 0.5 * (double)deltaRotation.y;
	double dz = 0.5 * (double)deltaRotation.z;
	double qdx = ( dy * q1z - dz * q1y ) + q1s * dx;
	double qdy = ( dz * q1x - dx * q1z ) + q1s * dy;
	double qdz = ( dx * q1y - dy * q1x ) + q1s * dz;
	double qds = -( dx * q1x + dy * q1y + dz * q1z );
	double q2x = q1x + qdx;
	double q2y = q1y + qdy;
	double q2z = q1z + qdz;
	double q2s = q1s + qds;
	double lenSq = q2x * q2x + q2y * q2y + q2z * q2z + q2s * q2s;
	if ( isfinite( lenSq ) && lenSq > 0.0 )
	{
		double invLen = 1.0 / sqrt( lenSq );
		return (b3Quat){ { (float)( q2x * invLen ), (float)( q2y * invLen ), (float)( q2z * invLen ) }, (float)( q2s * invLen ) };
	}
	return q1;
}

static bool b3IsValidPosSafe( b3Pos p )
{
	return isfinite( p.x ) && isfinite( p.y ) && isfinite( p.z );
}

static bool b3IsValidProxyAABB( b3AABB aabb )
{
	if ( !b3IsValidAABB( aabb ) )
	{
		return false;
	}
	float huge = B3_HUGE;
	float dx = aabb.upperBound.x - aabb.lowerBound.x;
	float dy = aabb.upperBound.y - aabb.lowerBound.y;
	float dz = aabb.upperBound.z - aabb.lowerBound.z;
	return isfinite( dx ) && dx < huge && isfinite( dy ) && dy < huge && isfinite( dz ) && dz < huge;
}

static bool b3BodyPoseHasValidProxies( b3World* world, b3Body* body, b3WorldTransform transform, b3Pos center, float speculativeScalar )
{
	if ( !b3IsValidPosSafe( center ) || !b3IsValidPosSafe( transform.p ) || !b3IsValidQuat( transform.q ) )
	{
		return false;
	}
	int shapeId = body->headShapeId;
	while ( shapeId != B3_NULL_INDEX )
	{
		b3Shape* shape = b3Array_Get( world->shapes, shapeId );
		b3AABB aabb = b3ComputeFatShapeAABB( shape, transform, speculativeScalar );
		b3AABB fat = b3AABB_Inflate( aabb, shape->aabbMargin );
		if ( !b3IsValidProxyAABB( aabb ) || !b3IsValidProxyAABB( fat ) )
		{
			return false;
		}
		shapeId = shape->nextShapeId;
	}
	return true;
}"#;
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                "#include <stddef.h>",
                &format!("#include <stddef.h>\n{SAFE_SOLVER_HELPERS}"),
            ),
            (
                r#"		b3Vec3 linearVelocityDelta = b3Blend2( h * sim->invMass, sim->force, h * gravityScale, gravity );
		v = b3MulAdd( linearVelocityDelta, linearDamping, v );

		b3Vec3 angularVelocityDelta = b3MulSV( h, b3MulMV( sim->invInertiaWorld, sim->torque ) );
		w = b3MulAdd( angularVelocityDelta, angularDamping, w );"#,
                r#"		b3Vec3 linearVelocityDelta = b3Blend2( h * sim->invMass, sim->force, h * gravityScale, gravity );
		v = b3MulAdd( linearVelocityDelta, linearDamping, v );
		if ( !b3IsValidVec3( v ) )
		{
			bool capped = false;
			v = b3ClampSpeedSafe( v, context->maxLinearVelocity, &capped );
			if ( capped )
			{
				state->flags |= b3_isSpeedCapped;
			}
		}

		b3Vec3 angularVelocityDelta = b3MulSV( h, b3MulMV( sim->invInertiaWorld, sim->torque ) );
		w = b3MulAdd( angularVelocityDelta, angularDamping, w );
		if ( !b3IsValidVec3( w ) )
		{
			bool capped = false;
			w = b3ClampSpeedSafe( w, B3_MAX_ROTATION * context->inv_dt, &capped );
			if ( capped )
			{
				state->flags |= b3_isSpeedCapped;
			}
		}"#,
            ),
            (
                r#"				omega2 = b3Sub( omega2, b3Solve3( J, b ) );
			}

			w = b3RotateVector( q, omega2 );"#,
                r#"				b3Vec3 nextOmega = b3Sub( omega2, b3Solve3( J, b ) );
				if ( !b3IsValidVec3( nextOmega ) )
				{
					omega2 = omega1;
					break;
				}
				omega2 = nextOmega;
			}

			b3Vec3 nextW = b3RotateVector( q, omega2 );
			if ( b3IsValidVec3( nextW ) )
			{
				w = nextW;
			}"#,
            ),
            (
                r#"		// Clamp to max linear speed
		if ( b3Dot( v, v ) > maxLinearSpeedSquared )
		{
			float ratio = maxLinearSpeed / b3Length( v );
			v = b3MulSV( ratio, v );
			state->flags |= b3_isSpeedCapped;
		}

		// Clamp to max angular speed
		if ( b3Dot( w, w ) > maxAngularSpeedSquared && ( state->flags & b3_allowFastRotation ) == 0 )
		{
			float ratio = maxAngularSpeed / b3Length( w );
			w = b3MulSV( ratio, w );
			state->flags |= b3_isSpeedCapped;
		}"#,
                r#"		// Clamp to max linear speed without 0 * Inf = NaN or underflow/narrowing loss
		{
			bool capped = false;
			v = b3ClampSpeedSafe( v, maxLinearSpeed, &capped );
			if ( capped )
			{
				state->flags |= b3_isSpeedCapped;
			}
		}

		// Clamp to max angular speed without 0 * Inf = NaN
		if ( ( state->flags & b3_allowFastRotation ) == 0 || !b3IsValidVec3( w ) )
		{
			bool capped = false;
			w = b3ClampSpeedSafe( w, maxAngularSpeed, &capped );
			if ( capped )
			{
				state->flags |= b3_isSpeedCapped;
			}
		}"#,
            ),
            (
                r#"		state->linearVelocity = v;
		state->angularVelocity = w;
		state->deltaPosition = b3MulAdd( state->deltaPosition, h, v );
		state->deltaRotation = b3IntegrateRotation( state->deltaRotation, b3MulSV( h, w ) );"#,
                r#"		state->linearVelocity = v;
		state->angularVelocity = w;
		b3Vec3 nextDeltaPosition = b3MulAdd( state->deltaPosition, h, v );
		if ( !b3IsValidVec3( nextDeltaPosition ) )
		{
			float posLimit = FLT_MAX * 0.25f;
			nextDeltaPosition.x = isfinite( nextDeltaPosition.x ) ? b3ClampFloat( nextDeltaPosition.x, -posLimit, posLimit ) : ( nextDeltaPosition.x > 0.0f ? posLimit : -posLimit );
			nextDeltaPosition.y = isfinite( nextDeltaPosition.y ) ? b3ClampFloat( nextDeltaPosition.y, -posLimit, posLimit ) : ( nextDeltaPosition.y > 0.0f ? posLimit : -posLimit );
			nextDeltaPosition.z = isfinite( nextDeltaPosition.z ) ? b3ClampFloat( nextDeltaPosition.z, -posLimit, posLimit ) : ( nextDeltaPosition.z > 0.0f ? posLimit : -posLimit );
			state->flags |= b3_isSpeedCapped;
		}
		state->deltaPosition = nextDeltaPosition;
		b3Vec3 angleDelta = b3MulSV( h, w );
		if ( !b3IsValidVec3( angleDelta ) )
		{
			bool rotCapped = false;
			angleDelta = b3ClampSpeedSafe( angleDelta, B3_MAX_ROTATION, &rotCapped );
			state->flags |= b3_isSpeedCapped;
		}
		state->deltaRotation = b3IntegrateRotationSafe( state->deltaRotation, angleDelta );"#,
            ),
            (
                "if ( output.fraction <= continuousContext->fraction && continuousContext->sensorCount < B2_MAX_CONTINUOUS_SENSOR_HITS )",
                "if ( ( output.state == b3_toiStateHit || output.state == b3_toiStateOverlapped ) && output.fraction <= continuousContext->fraction && continuousContext->sensorCount < B2_MAX_CONTINUOUS_SENSOR_HITS )",
            ),
            (
                "if ( didHit && ( ( shape->flags & b3_enablePreSolveEvents ) || ( fastShape->flags & b3_enablePreSolveEvents ) ) )",
                "if ( didHit && world->preSolveFcn != NULL && ( ( shape->flags & b3_enablePreSolveEvents ) || ( fastShape->flags & b3_enablePreSolveEvents ) ) )",
            ),
            (
                r#"		// xf2 is relative to the base, so translate the box back to world space, rounding outward
		b3AABB box2 = b3OffsetAABB( b3ComputeShapeAABB( fastShape, xf2 ), base );"#,
                r#"		// Evaluate the endpoint in world space directly so huge relative sweeps never shrink the bounds
		b3AABB box2 = b3ComputeFatShapeAABB( fastShape, fastBodySim->transform, B3_SPECULATIVE_DISTANCE );"#,
            ),
            (
                r#"		b3AABB sweptBox = b3AABB_Union( box1, box2 );
		b3DynamicTree_Query( staticTree, sweptBox, B3_DEFAULT_MASK_BITS, false, b3ContinuousQueryCallback, &context );

		if ( isBullet )
		{
			b3DynamicTree_Query( kinematicTree, sweptBox, B3_DEFAULT_MASK_BITS, false, b3ContinuousQueryCallback, &context );
			b3DynamicTree_Query( dynamicTree, sweptBox, B3_DEFAULT_MASK_BITS, false, b3ContinuousQueryCallback, &context );
		}"#,
                r#"		b3AABB sweptBox = b3AABB_Union( box1, box2 );
		bool requireAllBits = fastShape->filter.groupIndex > 0;
		uint64_t queryMask = requireAllBits ? 0 : B3_DEFAULT_MASK_BITS;
		b3DynamicTree_Query( staticTree, sweptBox, queryMask, requireAllBits, b3ContinuousQueryCallback, &context );

		if ( isBullet )
		{
			b3DynamicTree_Query( kinematicTree, sweptBox, queryMask, requireAllBits, b3ContinuousQueryCallback, &context );
			b3DynamicTree_Query( dynamicTree, sweptBox, queryMask, requireAllBits, b3ContinuousQueryCallback, &context );
		}"#,
            ),
            (
                r#"	if ( context.fraction < 1.0f )
	{
		// Handle time of impact event. The sweep is relative to the base, so re-add the base
		// to return the advanced pose to world space.
		b3Quat q = b3NLerp( sweep.q1, sweep.q2, context.fraction );
		b3Vec3 c = b3Lerp( sweep.c1, sweep.c2, context.fraction );
		b3Vec3 origin = b3Sub( c, b3RotateVector( q, sweep.localCenter ) );

		// Advance body
		b3WorldTransform transform = { b3OffsetPos( base, origin ), q };
		b3Pos center = b3OffsetPos( base, c );
		fastBodySim->transform = transform;
		fastBodySim->center = center;
		fastBodySim->rotation0 = q;
		fastBodySim->center0 = center;
		fastBodySim->flags |= b3_hadTimeOfImpact;

		// Timeloss means there is a lost gravity contribution. Other forces and torques are ignored for now.
		b3BodyState* fastBodyState = b3Array_Get( awakeSet->bodyStates, bodySimIndex );
		b3Vec3 v = fastBodyState->linearVelocity;
		float timeLoss = ( 1.0f - context.fraction ) * dt;
		b3Vec3 dv = b3MulSV( -timeLoss * fastBodySim->gravityScale, world->gravity );
		fastBodyState->linearVelocity = b3Add( v, dv );

		// The move event was written before CCD, so correct it with the impact pose
		b3BodyMoveEvent* event = b3Array_Get( world->bodyMoveEvents, bodySimIndex );
		event->transform = fastBodySim->transform;

		// Prepare AABBs for broad-phase.
		// Even though a body is fast, it may not move much. So the AABB may not need enlargement.

		shapeId = fastBody->headShapeId;
		while ( shapeId != B3_NULL_INDEX )
		{
			b3Shape* shape = b3Array_Get( world->shapes, shapeId );

			// Must recompute aabb at the interpolated transform
			b3AABB aabb = b3ComputeFatShapeAABB( shape, transform, speculativeScalar );
			shape->aabb = aabb;

			b3AABB* shapeFatAABB = world->fatAABBs.data + shapeId;
			if ( b3AABB_Contains( *shapeFatAABB, aabb ) == false )
			{
				*shapeFatAABB = b3AABB_Inflate( aabb, shape->aabbMargin );

				// Regular bodies mark the hierarchy as moved using atomic operations.
				// Bullets are handled separately at a later stage.
				if ( isBullet == false )
				{
					b3BroadPhase_MarkProxyMoved( &world->broadPhase, shape->proxyKey, *shapeFatAABB );
				}
				else
				{
					fastBodySim->flags |= b3_enlargeBulletBounds;
				}
			}

			shapeId = shape->nextShapeId;
		}
	}
	else"#,
                r#"	bool committedToi = false;
	if ( context.fraction < 1.0f )
	{
		// Handle time of impact event. Validate all shape proxies before committing pose/events.
		b3Quat q = b3NLerp( sweep.q1, sweep.q2, context.fraction );
		b3Vec3 c = b3Lerp( sweep.c1, sweep.c2, context.fraction );
		b3Vec3 origin = b3Sub( c, b3RotateVector( q, sweep.localCenter ) );
		b3WorldTransform transform = { b3OffsetPos( base, origin ), q };
		b3Pos center = b3OffsetPos( base, c );

		if ( b3BodyPoseHasValidProxies( world, fastBody, transform, center, speculativeScalar ) )
		{
			committedToi = true;
			fastBodySim->transform = transform;
			fastBodySim->center = center;
			fastBodySim->rotation0 = q;
			fastBodySim->center0 = center;
			fastBodySim->flags |= b3_hadTimeOfImpact;

			// Sync world inverse inertia for the rolled-back orientation (critical for delayed bullets)
			b3Matrix3 rotationMatrix = b3MakeMatrixFromQuat( q );
			fastBodySim->invInertiaWorld = b3MulMM( b3MulMM( rotationMatrix, fastBodySim->invInertiaLocal ), b3Transpose( rotationMatrix ) );

			// Timeloss gravity compensation in double precision + speed limit guard
			b3BodyState* fastBodyState = b3Array_Get( awakeSet->bodyStates, bodySimIndex );
			b3Vec3 v = fastBodyState->linearVelocity;
			double scale = -(double)( ( 1.0f - context.fraction ) * dt ) * (double)fastBodySim->gravityScale;
			double vx = (double)v.x + scale * (double)world->gravity.x;
			double vy = (double)v.y + scale * (double)world->gravity.y;
			double vz = (double)v.z + scale * (double)world->gravity.z;
			b3Vec3 nextV = { (float)vx, (float)vy, (float)vz };
			bool speedCapped = false;
			nextV = b3ClampSpeedSafe( nextV, world->maxLinearSpeed, &speedCapped );
			fastBodyState->linearVelocity = nextV;
			if ( speedCapped )
			{
				fastBodyState->flags |= b3_isSpeedCapped;
			}

			// The move event was written before CCD, so correct it with the impact pose
			b3BodyMoveEvent* event = b3Array_Get( world->bodyMoveEvents, bodySimIndex );
			event->transform = fastBodySim->transform;

			shapeId = fastBody->headShapeId;
			while ( shapeId != B3_NULL_INDEX )
			{
				b3Shape* shape = b3Array_Get( world->shapes, shapeId );
				b3AABB aabb = b3ComputeFatShapeAABB( shape, transform, speculativeScalar );
				shape->aabb = aabb;

				b3AABB* shapeFatAABB = world->fatAABBs.data + shapeId;
				b3AABB candidateFat = b3AABB_Inflate( aabb, shape->aabbMargin );
				if ( b3IsValidProxyAABB( candidateFat ) && b3AABB_Contains( *shapeFatAABB, aabb ) == false )
				{
					*shapeFatAABB = candidateFat;
					if ( isBullet == false )
					{
						b3BroadPhase_MarkProxyMoved( &world->broadPhase, shape->proxyKey, *shapeFatAABB );
					}
					else
					{
						fastBodySim->flags |= b3_enlargeBulletBounds;
					}
				}

				shapeId = shape->nextShapeId;
			}
		}
	}
	if ( !committedToi )"#,
            ),
            (
                r#"			b3AABB* shapeFatAABB = world->fatAABBs.data + shapeId;
			if ( b3AABB_Contains( *shapeFatAABB, shape->aabb ) == false )
			{
				*shapeFatAABB = b3AABB_Inflate( shape->aabb, shape->aabbMargin );

				if ( isBullet == false )
				{
					b3BroadPhase_MarkProxyMoved( &world->broadPhase, shape->proxyKey, *shapeFatAABB );
				}
				else
				{
					fastBodySim->flags |= b3_enlargeBulletBounds;
				}
			}"#,
                r#"			b3AABB* shapeFatAABB = world->fatAABBs.data + shapeId;
			b3AABB candidateFat = b3AABB_Inflate( shape->aabb, shape->aabbMargin );
			if ( b3IsValidProxyAABB( candidateFat ) && b3AABB_Contains( *shapeFatAABB, shape->aabb ) == false )
			{
				*shapeFatAABB = candidateFat;

				if ( isBullet == false )
				{
					b3BroadPhase_MarkProxyMoved( &world->broadPhase, shape->proxyKey, *shapeFatAABB );
				}
				else
				{
					fastBodySim->flags |= b3_enlargeBulletBounds;
				}
			}"#,
            ),
            (
                r#"		b3Vec3 v = state->linearVelocity;
		b3Vec3 w = state->angularVelocity;
		b3Vec3 localOmega = b3InvRotateVector( sim->transform.q, w );
		b3Vec3 localDeltaRotation = b3InvRotateVector( sim->transform.q, state->deltaRotation.v );

		if ( b3IsValidVec3( v ) == false || b3IsValidVec3( w ) == false )
		{
			const char* name = b3FindNameWithDefault( &world->names, bodies[sim->bodyId].nameId, "NULL" );
			b3Log( "unstable: %s", name );
		}

		B3_ASSERT( b3IsValidVec3( v ) );
		B3_ASSERT( b3IsValidVec3( w ) );

		sim->center = b3OffsetPos( sim->center, state->deltaPosition );
		sim->transform.q = b3NormalizeQuat( b3MulQuat( state->deltaRotation, sim->transform.q ) );

		// Use the velocity of the farthest point on the body to account for rotation.
		b3Vec3 velocityArc = b3ModifiedCross( b3Abs( localOmega ), sim->maxExtent );
		float maxVelocity = b3Length( v ) + b3Length( velocityArc );

		// Sleep needs to observe position correction as well as true velocity.
		// q = [sin(theta/2) * v, cos(theta/2)]
		// for small angles abs(theta) ~= 2 * length(sin(theta/2) * v)
		b3Vec3 rotationArc = b3ModifiedCross( b3Abs( localDeltaRotation ), sim->maxExtent );
		float maxDeltaPosition = b3Length( state->deltaPosition ) + 2.0f * b3Length( rotationArc );

		// Position correction is not as important for sleep as true velocity.
		float positionSleepFactor = 0.5f;
		float sleepVelocity = b3MaxFloat( maxVelocity, positionSleepFactor * invTimeStep * maxDeltaPosition );

		// reset state deltas
		state->deltaPosition = b3Vec3_zero;
		state->deltaRotation = b3Quat_identity;

		sim->transform.p = b3OffsetPos( sim->center, b3Neg( b3RotateVector( sim->transform.q, sim->localCenter ) ) );

		// cache miss here, however I need the shape list below
		b3Body* body = bodies + sim->bodyId;"#,
                r#"		b3Vec3 v = state->linearVelocity;
		b3Vec3 w = state->angularVelocity;
		if ( !b3IsValidVec3( v ) )
		{
			bool capped = false;
			v = b3ClampSpeedSafe( v, stepContext->maxLinearVelocity, &capped );
			state->linearVelocity = v;
			state->flags |= b3_isSpeedCapped;
		}
		if ( !b3IsValidVec3( w ) )
		{
			bool capped = false;
			w = b3ClampSpeedSafe( w, B3_MAX_ROTATION * invTimeStep, &capped );
			state->angularVelocity = w;
			state->flags |= b3_isSpeedCapped;
		}
		b3Vec3 localOmega = b3InvRotateVector( sim->transform.q, w );
		b3Vec3 localDeltaRotation = b3InvRotateVector( sim->transform.q, state->deltaRotation.v );

		B3_ASSERT( b3IsValidVec3( v ) );
		B3_ASSERT( b3IsValidVec3( w ) );

		// cache miss here, however I need the shape list below
		b3Body* body = bodies + sim->bodyId;

		b3Pos prevCenter = sim->center;
		b3WorldTransform prevTransform = sim->transform;
		b3Pos nextCenter = b3OffsetPos( sim->center, state->deltaPosition );
		b3Quat nextQ = b3NormalizeQuat( b3MulQuat( state->deltaRotation, sim->transform.q ) );
		b3Pos nextP = b3OffsetPos( nextCenter, b3Neg( b3RotateVector( nextQ, sim->localCenter ) ) );
		b3WorldTransform nextTransform = { nextP, nextQ };
		bool poseClamped = false;
		if ( b3BodyPoseHasValidProxies( world, body, nextTransform, nextCenter, speculativeScalar ) )
		{
			sim->center = nextCenter;
			sim->transform = nextTransform;
		}
		else
		{
			poseClamped = true;
			b3Pos rotP = b3OffsetPos( prevCenter, b3Neg( b3RotateVector( nextQ, sim->localCenter ) ) );
			b3WorldTransform rotTransform = { rotP, nextQ };
			if ( b3BodyPoseHasValidProxies( world, body, rotTransform, prevCenter, speculativeScalar ) )
			{
				sim->center = prevCenter;
				sim->transform = rotTransform;
			}
			else
			{
				sim->center = prevCenter;
				sim->transform = prevTransform;
			}
			v = b3Vec3_zero;
			state->linearVelocity = b3Vec3_zero;
			state->deltaPosition = b3Vec3_zero;
			state->flags |= b3_isSpeedCapped;
		}

		// Use the velocity of the farthest point on the body to account for rotation.
		b3Vec3 velocityArc = b3ModifiedCross( b3Abs( localOmega ), sim->maxExtent );
		float maxVelocity = b3Length( v ) + b3Length( velocityArc );

		// Sleep needs to observe position correction as well as true velocity.
		// q = [sin(theta/2) * v, cos(theta/2)]
		// for small angles abs(theta) ~= 2 * length(sin(theta/2) * v)
		b3Vec3 rotationArc = b3ModifiedCross( b3Abs( localDeltaRotation ), sim->maxExtent );
		float maxDeltaPosition = b3Length( state->deltaPosition ) + 2.0f * b3Length( rotationArc );

		// Position correction is not as important for sleep as true velocity.
		float positionSleepFactor = 0.5f;
		float sleepVelocity = b3MaxFloat( maxVelocity, positionSleepFactor * invTimeStep * maxDeltaPosition );

		// reset state deltas
		state->deltaPosition = b3Vec3_zero;
		state->deltaRotation = b3Quat_identity;"#,
            ),
            (
                "if ( body->type == b3_dynamicBody && enableContinuous && maxMotion > safetyFactor * sim->minExtent )",
                "if ( !poseClamped && body->type == b3_dynamicBody && enableContinuous && maxMotion > safetyFactor * sim->minExtent )",
            ),
            (
                r#"	// Simulation too big
	B3_ASSERT( blockSize <= UINT16_MAX );

	for ( int i = 0; i < dim.count; ++i )
	{
		blocks[i].block.startIndex = i * blockSize;
		blocks[i].block.count = (uint16_t)blockSize;
		blocks[i].block.blockType = blockType;
		blocks[i].block.colorIndex = colorIndex;
		b3AtomicStoreInt( &blocks[i].syncIndex, 0 );
	}

	// The last block may not be full
	blocks[dim.count - 1].block.count = (uint16_t)( itemCount - ( dim.count - 1 ) * blockSize );"#,
                r#"	for ( int i = 0; i < dim.count; ++i )
	{
		blocks[i].block.startIndex = i * blockSize;
		blocks[i].block.count = blockSize;
		blocks[i].block.blockType = blockType;
		blocks[i].block.colorIndex = colorIndex;
		b3AtomicStoreInt( &blocks[i].syncIndex, 0 );
	}

	// The last block may not be full
	blocks[dim.count - 1].block.count = itemCount - ( dim.count - 1 ) * blockSize;"#,
            ),
            (
                r#"				if ( b3AABB_Contains( treeAABB, shapeFatAABB ) == false )
				{
					b3DynamicTree_EnlargeProxy( dynamicTree, proxyId, shapeFatAABB );
				}"#,
                r#"				if ( b3IsValidProxyAABB( shapeFatAABB ) && b3AABB_Contains( treeAABB, shapeFatAABB ) == false )
				{
					b3DynamicTree_EnlargeProxy( dynamicTree, proxyId, shapeFatAABB );
				}"#,
            ),
        ],
    )
    .unwrap()
}

/// Prevent GJK squared-distance overflow / empty-backup asserts and handle f32 TOI root
/// precision exhaustion cleanly without tripping validation traps.
pub fn prepare_distance_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                "#include \"box3d/constants.h\"",
                "#include \"box3d/constants.h\"\n#include <float.h>\n#include <math.h>",
            ),
            (
                "float distanceSq = FLT_MAX;",
                "double distanceSq = DBL_MAX;",
            ),
            (
                r#"		if ( solved == false )
		{
			// No progress - reconstruct last simplex
			B3_ASSERT( backup.count != 0 );
			simplex = backup;
			break;
		}"#,
                r#"		if ( solved == false )
		{
			// No progress - reconstruct last simplex if available
			if ( backup.count != 0 )
			{
				simplex = backup;
			}
			break;
		}"#,
            ),
            (
                "float oldDistanceSq = distanceSq;",
                "double oldDistanceSq = distanceSq;",
            ),
            (
                r#"		distanceSq = b3Dot( closestPoint, closestPoint );

		if ( distanceSq >= oldDistanceSq )
		{
			// No progress - reconstruct last simplex
			B3_ASSERT( backup.count != 0 );
			simplex = backup;
			break;
		}"#,
                r#"		distanceSq = (double)closestPoint.x * (double)closestPoint.x +
			(double)closestPoint.y * (double)closestPoint.y +
			(double)closestPoint.z * (double)closestPoint.z;

		if ( !( distanceSq < oldDistanceSq ) )
		{
			// No progress - reconstruct last simplex if available
			if ( backup.count != 0 )
			{
				simplex = backup;
			}
			break;
		}"#,
            ),
            (
                r#"	normal = b3Normalize( normal );
	if ( b3IsNormalized( normal ) == false )
	{
		// Treat as overlap
		distanceOutput.distance = 0.0f;
		distanceOutput.normal = b3Vec3_zero;
		return distanceOutput;
	}

	// Results stay in frame A
	distanceOutput.distance = b3Distance( localPointA, localPointB );
	distanceOutput.normal = normal;"#,
                r#"	double nx = (double)normal.x;
	double ny = (double)normal.y;
	double nz = (double)normal.z;
	double nlen = sqrt( nx * nx + ny * ny + nz * nz );
	if ( !( nlen > 0.0 ) || !isfinite( nlen ) )
	{
		// Treat as overlap
		distanceOutput.distance = 0.0f;
		distanceOutput.normal = b3Vec3_zero;
		return distanceOutput;
	}
	normal = (b3Vec3){ (float)( nx / nlen ), (float)( ny / nlen ), (float)( nz / nlen ) };

	// Results stay in frame A without f32 squared-distance overflow
	double dx = (double)localPointB.x - (double)localPointA.x;
	double dy = (double)localPointB.y - (double)localPointA.y;
	double dz = (double)localPointB.z - (double)localPointA.z;
	double dist = sqrt( dx * dx + dy * dy + dz * dz );
	distanceOutput.distance = dist > (double)FLT_MAX ? FLT_MAX : (float)dist;
	distanceOutput.normal = normal;"#,
            ),
            (
                r#"			// Check for overlap. This might happen if the root finder runs out of iterations.
			if ( s1 < target - tolerance )
			{
				// Failed!
				B3_VALIDATE( false );
				output.state = b3_toiStateFailed;
				output.fraction = t1;
				done = true;
				break;
			}"#,
                r#"			// Check for overlap. This might happen if the root finder runs out of iterations.
			if ( s1 < target - tolerance )
			{
				output.state = b3_toiStateFailed;
				output.fraction = t1;
				done = true;
				break;
			}"#,
            ),
            (
                r#"				if ( rootIterationCount == maxRootIterations )
				{
					B3_VALIDATE( false );
					break;
				}
			}

			// Restart the inner loop if we have a failing edge case.
			if ( rootIterationCount == maxRootIterations - 1 && function.type == b3_separationEdges )
			{
				B3_VALIDATE( false );"#,
                r#"				if ( rootIterationCount == maxRootIterations )
				{
					output.state = b3_toiStateFailed;
					output.fraction = t1;
					done = true;
					break;
				}
			}

			if ( done )
			{
				break;
			}

			// Restart the inner loop if we have a failing edge case.
			if ( rootIterationCount == maxRootIterations - 1 && function.type == b3_separationEdges )
			{"#,
            ),
        ],
    )
    .unwrap()
}

/// Prevent extreme motor-joint spring bias or velocity impulse clamping from synthesizing NaN
/// into cached impulses or body velocities.
pub fn prepare_motor_joint_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                r#"		b3Vec3 bias = b3MulSV( joint->angularSpring.biasRate, c );
		float massScale = joint->angularSpring.massScale;
		float impulseScale = joint->angularSpring.impulseScale;

		b3Vec3 cdot = b3Sub( wB, wA );

		float maxImpulse = context->h * joint->maxSpringTorque;
		b3Vec3 oldImpulse = joint->angularSpringImpulse;
		b3Vec3 impulse = b3MulSub( b3MulSV( -massScale, b3MulMV( joint->angularMass, b3Add( cdot, bias ) ) ), impulseScale, oldImpulse );
		joint->angularSpringImpulse = b3Add( oldImpulse, impulse );
		if ( b3LengthSquared( joint->angularSpringImpulse ) > maxImpulse * maxImpulse )
		{
			joint->angularSpringImpulse = b3MulSV( maxImpulse, b3Normalize( joint->angularSpringImpulse ) );
		}"#,
                r#"		float massScale = joint->angularSpring.massScale;
		float impulseScale = joint->angularSpring.impulseScale;
		b3Vec3 cdot = b3Sub( wB, wA );
		double rhsX = (double)cdot.x + (double)joint->angularSpring.biasRate * (double)c.x;
		double rhsY = (double)cdot.y + (double)joint->angularSpring.biasRate * (double)c.y;
		double rhsZ = (double)cdot.z + (double)joint->angularSpring.biasRate * (double)c.z;
		double rhsMax = fmax( fabs( rhsX ), fmax( fabs( rhsY ), fabs( rhsZ ) ) );
		double invScale = rhsMax > 1.0e18 ? ( 1.0e18 / rhsMax ) : 1.0;
		b3Vec3 scaledRhs = { (float)( rhsX * invScale ), (float)( rhsY * invScale ), (float)( rhsZ * invScale ) };
		b3Vec3 solved = b3MulMV( joint->angularMass, scaledRhs );

		float maxImpulse = context->h * joint->maxSpringTorque;
		b3Vec3 oldImpulse = joint->angularSpringImpulse;
		b3Vec3 impulse = b3Vec3_zero;
		double nx = (double)oldImpulse.x * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)solved.x / invScale );
		double ny = (double)oldImpulse.y * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)solved.y / invScale );
		double nz = (double)oldImpulse.z * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)solved.z / invScale );
		double nlen = sqrt( nx * nx + ny * ny + nz * nz );
		if ( isfinite( nlen ) && nlen > (double)maxImpulse && nlen > 0.0 )
		{
			double s = (double)maxImpulse / nlen;
			joint->angularSpringImpulse = (b3Vec3){ (float)( nx * s ), (float)( ny * s ), (float)( nz * s ) };
		}
		else if ( isfinite( nx ) && isfinite( ny ) && isfinite( nz ) )
		{
			joint->angularSpringImpulse = (b3Vec3){ (float)nx, (float)ny, (float)nz };
		}
		else
		{
			bool capped = false;
			joint->angularSpringImpulse = b3ClampSpeedSafe( (b3Vec3){ (float)nx, (float)ny, (float)nz }, maxImpulse, &capped );
		}"#,
            ),
            (
                r#"		if ( b3LengthSquared( joint->angularVelocityImpulse ) > maxImpulse * maxImpulse )
		{
			joint->angularVelocityImpulse = b3MulSV( maxImpulse, b3Normalize( joint->angularVelocityImpulse ) );
		}"#,
                r#"		{
			bool capped = false;
			joint->angularVelocityImpulse = b3ClampSpeedSafe( joint->angularVelocityImpulse, maxImpulse, &capped );
		}"#,
            ),
            (
                r#"		b3Vec3 bias = b3MulSV( joint->linearSpring.biasRate, c );
		float massScale = joint->linearSpring.massScale;
		float impulseScale = joint->linearSpring.impulseScale;

		b3Vec3 cdot = b3Sub( b3Add( vB, b3Cross( wB, rB ) ), b3Add( vA, b3Cross( wA, rA ) ) );

		b3Vec3 b = b3SolvePointConstraint( mA, mB, base->invIA, base->invIB, rA, rB, b3Add( cdot, bias ) );

		b3Vec3 oldImpulse = joint->linearSpringImpulse;
		b3Vec3 impulse = b3MulSub( b3MulSV( -massScale, b ), impulseScale, oldImpulse );
		float maxImpulse = context->h * joint->maxSpringForce;
		joint->linearSpringImpulse = b3Add( joint->linearSpringImpulse, impulse );

		if ( b3LengthSquared( joint->linearSpringImpulse ) > maxImpulse * maxImpulse )
		{
			joint->linearSpringImpulse = b3MulSV( maxImpulse, b3Normalize( joint->linearSpringImpulse ) );
		}"#,
                r#"		float massScale = joint->linearSpring.massScale;
		float impulseScale = joint->linearSpring.impulseScale;
		b3Vec3 cdot = b3Sub( b3Add( vB, b3Cross( wB, rB ) ), b3Add( vA, b3Cross( wA, rA ) ) );
		double rhsX = (double)cdot.x + (double)joint->linearSpring.biasRate * (double)c.x;
		double rhsY = (double)cdot.y + (double)joint->linearSpring.biasRate * (double)c.y;
		double rhsZ = (double)cdot.z + (double)joint->linearSpring.biasRate * (double)c.z;
		double rhsMax = fmax( fabs( rhsX ), fmax( fabs( rhsY ), fabs( rhsZ ) ) );
		double invScale = rhsMax > 1.0e18 ? ( 1.0e18 / rhsMax ) : 1.0;
		b3Vec3 scaledRhs = { (float)( rhsX * invScale ), (float)( rhsY * invScale ), (float)( rhsZ * invScale ) };
		b3Vec3 b = b3SolvePointConstraint( mA, mB, base->invIA, base->invIB, rA, rB, scaledRhs );

		b3Vec3 oldImpulse = joint->linearSpringImpulse;
		b3Vec3 impulse = b3Vec3_zero;
		float maxImpulse = context->h * joint->maxSpringForce;
		double nx = (double)oldImpulse.x * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)b.x / invScale );
		double ny = (double)oldImpulse.y * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)b.y / invScale );
		double nz = (double)oldImpulse.z * ( 1.0 - (double)impulseScale ) - (double)massScale * ( (double)b.z / invScale );
		double nlen = sqrt( nx * nx + ny * ny + nz * nz );
		if ( isfinite( nlen ) && nlen > (double)maxImpulse && nlen > 0.0 )
		{
			double s = (double)maxImpulse / nlen;
			joint->linearSpringImpulse = (b3Vec3){ (float)( nx * s ), (float)( ny * s ), (float)( nz * s ) };
		}
		else if ( isfinite( nx ) && isfinite( ny ) && isfinite( nz ) )
		{
			joint->linearSpringImpulse = (b3Vec3){ (float)nx, (float)ny, (float)nz };
		}
		else
		{
			bool capped = false;
			joint->linearSpringImpulse = b3ClampSpeedSafe( (b3Vec3){ (float)nx, (float)ny, (float)nz }, maxImpulse, &capped );
		}"#,
            ),
            (
                r#"		if ( b3LengthSquared( joint->linearVelocityImpulse ) > maxImpulse * maxImpulse )
		{
			joint->linearVelocityImpulse = b3MulSV( maxImpulse, b3Normalize( joint->linearVelocityImpulse ) );
		}"#,
                r#"		{
			bool capped = false;
			joint->linearVelocityImpulse = b3ClampSpeedSafe( joint->linearVelocityImpulse, maxImpulse, &capped );
		}"#,
            ),
        ],
    )
    .unwrap()
}

/// Prevent extreme prismatic-joint spring target translations from overflowing bias/impulse
/// calculations into non-finite body velocities mid-solve.
pub fn prepare_prismatic_joint_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                r#"		// Get the substep relative rotation
		float c = jointTranslation - targetTranslation;

		float bias = joint->springSoftness.biasRate * c;
		float massScale = joint->springSoftness.massScale;
		float impulseScale = joint->springSoftness.impulseScale;

		b3Vec3 vRel = b3Sub( b3Sub( b3Add( vB, b3Cross( wB, rB ) ), vA ), b3Cross( wA, b3Add( rA, d ) ) );
		float cdot = b3Dot( vRel, jointAxis );
		float deltaImpulse = -massScale * axialMass * ( cdot + bias ) - impulseScale * joint->springImpulse;
		joint->springImpulse += deltaImpulse;"#,
                r#"		// Compute spring bias/impulse in double precision and keep cached impulse finite
		double c = (double)jointTranslation - (double)targetTranslation;
		double bias = (double)joint->springSoftness.biasRate * c;
		float massScale = joint->springSoftness.massScale;
		float impulseScale = joint->springSoftness.impulseScale;

		b3Vec3 vRel = b3Sub( b3Sub( b3Add( vB, b3Cross( wB, rB ) ), vA ), b3Cross( wA, b3Add( rA, d ) ) );
		float cdot = b3Dot( vRel, jointAxis );
		double oldSpringImpulse = (double)joint->springImpulse;
		double deltaImpulseD = -(double)massScale * (double)axialMass * ( (double)cdot + bias ) - (double)impulseScale * oldSpringImpulse;
		double maxImpulse = (double)FLT_MAX * 0.25 * fmin( 1.0, (double)context->h );
		double nextSpringImpulse = oldSpringImpulse + deltaImpulseD;
		if ( !isfinite( nextSpringImpulse ) )
		{
			nextSpringImpulse = deltaImpulseD > 0.0 ? maxImpulse : ( deltaImpulseD < 0.0 ? -maxImpulse : 0.0 );
		}
		else if ( nextSpringImpulse > maxImpulse )
		{
			nextSpringImpulse = maxImpulse;
		}
		else if ( nextSpringImpulse < -maxImpulse )
		{
			nextSpringImpulse = -maxImpulse;
		}
		float deltaImpulse = (float)( nextSpringImpulse - oldSpringImpulse );
		joint->springImpulse = (float)nextSpringImpulse;"#,
            ),
            (
                r#"	B3_ASSERT( b3IsValidVec3( vA ) );
	B3_ASSERT( b3IsValidVec3( wA ) );
	B3_ASSERT( b3IsValidVec3( vB ) );
	B3_ASSERT( b3IsValidVec3( wB ) );"#,
                r#"	if ( !b3IsValidVec3( vA ) ) { bool capped = false; vA = b3ClampSpeedSafe( vA, context->maxLinearVelocity, &capped ); }
	if ( !b3IsValidVec3( wA ) ) { bool capped = false; wA = b3ClampSpeedSafe( wA, B3_MAX_ROTATION * context->inv_dt, &capped ); }
	if ( !b3IsValidVec3( vB ) ) { bool capped = false; vB = b3ClampSpeedSafe( vB, context->maxLinearVelocity, &capped ); }
	if ( !b3IsValidVec3( wB ) ) { bool capped = false; wB = b3ClampSpeedSafe( wB, B3_MAX_ROTATION * context->inv_dt, &capped ); }
	B3_ASSERT( b3IsValidVec3( vA ) );
	B3_ASSERT( b3IsValidVec3( wA ) );
	B3_ASSERT( b3IsValidVec3( vB ) );
	B3_ASSERT( b3IsValidVec3( wB ) );"#,
            ),
        ],
    )
    .unwrap()
}

pub fn prepare_timer_c(original: &Path, source: &str) -> String {
    let needle = "\tstatic b3SetThreadDescriptionFn pfn = NULL;\n\tstatic int resolved = 0;\n\n\tif ( resolved == 0 )";
    let replacement =
        "\tb3SetThreadDescriptionFn pfn = NULL;\n\tint resolved = 0;\n\n\tif ( resolved == 0 )";
    patch_c_source(original, source, &[replacement], &[(needle, replacement)])
        .unwrap_or_else(|| source.replace("\r\n", "\n"))
}

/// Keep sensor overlaps in relative precision, honor positive `groupIndex` override
/// in broadphase tree pre-filtering, and zero `b3Visitor` padding before storing entries.
pub fn prepare_sensor_c(original: &Path, source: &str) -> String {
    let context = "b3WorldTransform transform;\n} b3SensorQueryContext;";
    let transform = "b3WorldTransform transform = b3GetBodyTransformQuick( world, body );";
    let overlap = concat!(
        "b3Transform sensorTransform = { b3Vec3_zero, queryContext->transform.q };\n",
        "\tb3Transform otherTransform = b3ToRelativeTransform( b3GetBodyTransform( world, otherShape->bodyId ), queryContext->transform.p );\n\n",
        "\tbool overlap = b3OverlapSensor( sensorShape, sensorTransform, otherShape, otherTransform );",
    );
    let visitor_init = concat!(
        "\tb3Visitor* shapeRef = b3Array_Emplace( sensor->overlaps2 );\n",
        "\tmemset( shapeRef, 0, sizeof( b3Visitor ) );\n",
        "\tshapeRef->shapeId = shapeId;\n",
        "\tshapeRef->generation = otherShape->generation;",
    );
    let query_mask = concat!(
        "\t\t// Positive groupIndex overrides category/mask filtering in b3ShouldShapesCollide,\n",
        "\t\t// including categoryBits == 0 (requireAllBits=true with mask=0 matches every leaf).\n",
        "\t\tbool requireAllBits = sensorShape->filter.groupIndex > 0;\n",
        "\t\tuint64_t queryMask = requireAllBits ? 0 : sensorShape->filter.maskBits;\n",
        "\t\tb3DynamicTree_Query( trees + 0, queryBounds, queryMask, requireAllBits, b3SensorQueryCallback,\n",
        "\t\t\t\t\t\t\t &queryContext );\n",
        "\t\tb3DynamicTree_Query( trees + 1, queryBounds, queryMask, requireAllBits, b3SensorQueryCallback,\n",
        "\t\t\t\t\t\t\t &queryContext );\n",
        "\t\tb3DynamicTree_Query( trees + 2, queryBounds, queryMask, requireAllBits, b3SensorQueryCallback,\n",
        "\t\t\t\t\t\t\t &queryContext );",
    );
    patch_c_source(
        original,
        source,
        &[context, transform, overlap, visitor_init, query_mask],
        &[
            ("b3Transform transform;\n} b3SensorQueryContext;", context),
            (
                "b3Transform transform = b3ToRelativeTransform( b3GetBodyTransformQuick( world, body ), b3Pos_zero );",
                transform,
            ),
            (
                concat!(
                    "b3Transform otherTransform = b3ToRelativeTransform( b3GetBodyTransform( world, otherShape->bodyId ), b3Pos_zero );\n\n",
                    "\tbool overlap = b3OverlapSensor( sensorShape, queryContext->transform, otherShape, otherTransform );",
                ),
                overlap,
            ),
            (
                concat!(
                    "\tb3Visitor* shapeRef = b3Array_Emplace( sensor->overlaps2 );\n",
                    "\tshapeRef->shapeId = shapeId;\n",
                    "\tshapeRef->generation = otherShape->generation;",
                ),
                visitor_init,
            ),
            (
                concat!(
                    "\t\t// Query all trees\n",
                    "\t\tb3DynamicTree_Query( trees + 0, queryBounds, sensorShape->filter.maskBits, false, b3SensorQueryCallback,\n",
                    "\t\t\t\t\t\t\t &queryContext );\n",
                    "\t\tb3DynamicTree_Query( trees + 1, queryBounds, sensorShape->filter.maskBits, false, b3SensorQueryCallback,\n",
                    "\t\t\t\t\t\t\t &queryContext );\n",
                    "\t\tb3DynamicTree_Query( trees + 2, queryBounds, sensorShape->filter.maskBits, false, b3SensorQueryCallback,\n",
                    "\t\t\t\t\t\t\t &queryContext );",
                ),
                query_mask,
            ),
        ],
    )
    .unwrap_or_else(|| source.replace("\r\n", "\n"))
}

/// Sync world center and awake velocity when removing the last shape zeroes `localCenter`,
/// and saturate accumulated force/torque so repeated finite loads never store +/-Inf.
pub fn prepare_body_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                "#include <stddef.h>",
                r#"#include <stddef.h>
#include <float.h>

static b3Vec3 b3AddSaturateVec3( b3Vec3 a, b3Vec3 b )
{
	b3Vec3 r = b3Add( a, b );
	r.x = b3ClampFloat( r.x, -FLT_MAX, FLT_MAX );
	r.y = b3ClampFloat( r.y, -FLT_MAX, FLT_MAX );
	r.z = b3ClampFloat( r.z, -FLT_MAX, FLT_MAX );
	return r;
}"#,
            ),
            (
                r#"	if ( body->headShapeId == B3_NULL_INDEX )
	{
		return;
	}"#,
                r#"	if ( body->headShapeId == B3_NULL_INDEX )
	{
		b3Pos oldCenter = bodySim->center;
		bodySim->center = bodySim->transform.p;
		bodySim->center0 = bodySim->center;

		b3BodyState* state = b3GetBodyState( world, body );
		if ( state != NULL )
		{
			b3Vec3 deltaLinear = b3Cross( state->angularVelocity, b3SubPos( bodySim->center, oldCenter ) );
			state->linearVelocity = b3Add( state->linearVelocity, deltaLinear );
		}
		return;
	}"#,
            ),
            (
                r#"		bodySim->force = b3Add( bodySim->force, force );
		bodySim->torque = b3Add( bodySim->torque, b3Cross( b3SubPos( point, bodySim->center ), force ) );"#,
                r#"		bodySim->force = b3AddSaturateVec3( bodySim->force, force );
		bodySim->torque = b3AddSaturateVec3( bodySim->torque, b3Cross( b3SubPos( point, bodySim->center ), force ) );"#,
            ),
            (
                r#"		b3BodySim* bodySim = b3GetBodySim( world, body );
		bodySim->force = b3Add( bodySim->force, force );
	}
}

void b3Body_ApplyTorque"#,
                r#"		b3BodySim* bodySim = b3GetBodySim( world, body );
		bodySim->force = b3AddSaturateVec3( bodySim->force, force );
	}
}

void b3Body_ApplyTorque"#,
            ),
            (
                r#"		b3BodySim* bodySim = b3GetBodySim( world, body );
		bodySim->torque = b3Add( bodySim->torque, torque );
	}
}"#,
                r#"		b3BodySim* bodySim = b3GetBodySim( world, body );
		bodySim->torque = b3AddSaturateVec3( bodySim->torque, torque );
	}
}"#,
            ),
            (
                r#"		float maxLinearSpeed = world->maxLinearSpeed;
		if ( b3LengthSquared( state->linearVelocity ) > maxLinearSpeed * maxLinearSpeed )
		{
			state->linearVelocity = b3MulSV( maxLinearSpeed, b3Normalize( state->linearVelocity ) );
		}

		b3Vec3 delta = b3MulMV( bodySim->invInertiaWorld"#,
                r#"		{
			bool capped = false;
			state->linearVelocity = b3ClampSpeedSafe( state->linearVelocity, world->maxLinearSpeed, &capped );
		}

		b3Vec3 delta = b3MulMV( bodySim->invInertiaWorld"#,
            ),
            (
                r#"		float maxLinearSpeed = world->maxLinearSpeed;
		if ( b3LengthSquared( state->linearVelocity ) > maxLinearSpeed * maxLinearSpeed )
		{
			state->linearVelocity = b3MulSV( maxLinearSpeed, b3Normalize( state->linearVelocity ) );
		}
	}
}

void b3Body_ApplyAngularImpulse"#,
                r#"		{
			bool capped = false;
			state->linearVelocity = b3ClampSpeedSafe( state->linearVelocity, world->maxLinearSpeed, &capped );
		}
	}
}

void b3Body_ApplyAngularImpulse"#,
            ),
        ],
    )
    .unwrap()
}

/// Zero pointer fields, geometry unions, and every interior/trailing struct padding hole
/// before raw snapshot serialization so deterministic recording bytes never depend on stack/heap residue.
pub fn prepare_world_snapshot_c(original: &Path, source: &str) -> String {
    let helpers_needle = "// POD array: count + raw bytes";
    let helpers_replacement = r#"static void b3ZeroSurfaceMaterialPadding( uint8_t* raw )
{
	size_t tail = offsetof( b3SurfaceMaterial, customColor ) + sizeof( ( (const b3SurfaceMaterial*)0 )->customColor );
	if ( sizeof( b3SurfaceMaterial ) > tail )
	{
		memset( raw + tail, 0, sizeof( b3SurfaceMaterial ) - tail );
	}
}

static void b3SerBodySimArray( b3RecBuffer* buf, const b3BodySim* data, int count )
{
	b3SnapW_I32( buf, count );
	size_t rotEnd = offsetof( b3BodySim, rotation0 ) + sizeof( ( (const b3BodySim*)0 )->rotation0 );
	size_t c0Off = offsetof( b3BodySim, center0 );
	size_t tail = offsetof( b3BodySim, bodyId ) + sizeof( ( (const b3BodySim*)0 )->bodyId );
	for ( int i = 0; i < count; ++i )
	{
		uint8_t raw[sizeof( b3BodySim )];
		memcpy( raw, data + i, sizeof( raw ) );
		if ( c0Off > rotEnd )
		{
			memset( raw + rotEnd, 0, c0Off - rotEnd );
		}
		if ( sizeof( raw ) > tail )
		{
			memset( raw + tail, 0, sizeof( raw ) - tail );
		}
		b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );
	}
}

static void b3SerVisitorArray( b3RecBuffer* buf, const b3Visitor* data, int count )
{
	b3SnapW_I32( buf, count );
	for ( int i = 0; i < count; ++i )
	{
		uint8_t raw[sizeof( b3Visitor )];
		memset( raw, 0, sizeof( raw ) );
		memcpy( raw + offsetof( b3Visitor, shapeId ), &data[i].shapeId, sizeof( data[i].shapeId ) );
		memcpy( raw + offsetof( b3Visitor, generation ), &data[i].generation, sizeof( data[i].generation ) );
		b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );
	}
}

// POD array: count + raw bytes"#;
    let hashset_needle = r#"	if ( hs->capacity > 0 )
	{
		b3SnapW_Bytes( buf, hs->items, (int)( hs->capacity * sizeof( b3SetItem ) ) );
	}"#;
    let hashset_replacement = r#"	if ( hs->capacity > 0 )
	{
		size_t tail = offsetof( b3SetItem, hash ) + sizeof( ( (const b3SetItem*)0 )->hash );
		for ( uint32_t i = 0; i < hs->capacity; ++i )
		{
			uint8_t raw[sizeof( b3SetItem )];
			memcpy( raw, hs->items + i, sizeof( raw ) );
			if ( sizeof( raw ) > tail )
			{
				memset( raw + tail, 0, sizeof( raw ) - tail );
			}
			b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );
		}
	}"#;
    let bodysim_needle = "\tb3SerPodArray( buf, set->bodySims );";
    let bodysim_replacement =
        "\tb3SerBodySimArray( buf, set->bodySims.data, set->bodySims.count );";
    let shape_needle = r#"		b3Shape shape = world->shapes.data[i];
		bool isLive = ( shape.id == i );

		// Null out pointer fields before writing the raw struct
		shape.materials = NULL;
		shape.userData = NULL;
		shape.userShape = NULL;
		// Zero the geometry union so free-slot images have deterministic bytes
		if ( !isLive )
		{
			memset( &shape.capsule, 0, sizeof( shape.capsule ) );
		}
		b3SnapW_Bytes( buf, &shape, sizeof( b3Shape ) );

		if ( !isLive )
		{
			// Free slot: no materials or geometry
			b3SnapW_I32( buf, 0 );	// materialCount
			b3SnapW_I32( buf, -1 ); // geometry kind sentinel
			continue;
		}

		// Owned material array. Only multi material meshes and compounds have one. A single material
		// already rode along inline in the struct image, so write a zero length for it.
		const b3Shape* src = world->shapes.data + i;
		if ( src->materials != NULL )
		{
			b3SnapW_I32( buf, src->materialCount );
			b3SnapW_Bytes( buf, src->materials, src->materialCount * (int)sizeof( b3SurfaceMaterial ) );
		}"#;
    let shape_replacement = r#"		const b3Shape* src = world->shapes.data + i;
		bool isLive = ( src->id == i );

		// Serialize through a byte buffer with pointers, padding holes, and geometry union zeroed.
		uint8_t raw[sizeof( b3Shape )];
		memcpy( raw, src, sizeof( raw ) );
		memset( raw + offsetof( b3Shape, materials ), 0, sizeof( src->materials ) );
		memset( raw + offsetof( b3Shape, userData ), 0, sizeof( src->userData ) );
		memset( raw + offsetof( b3Shape, userShape ), 0, sizeof( src->userShape ) );
		b3ZeroSurfaceMaterialPadding( raw + offsetof( b3Shape, material ) );
		{
			size_t filterTail = offsetof( b3Filter, groupIndex ) + sizeof( ( (const b3Filter*)0 )->groupIndex );
			if ( sizeof( b3Filter ) > filterTail )
			{
				memset( raw + offsetof( b3Shape, filter ) + filterTail, 0, sizeof( b3Filter ) - filterTail );
			}
		}
		{
			size_t afterFlags = offsetof( b3Shape, flags ) + sizeof( src->flags );
			memset( raw + afterFlags, 0, sizeof( raw ) - afterFlags );
		}
		b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );

		if ( !isLive )
		{
			// Free slot: no materials or geometry
			b3SnapW_I32( buf, 0 );	// materialCount
			b3SnapW_I32( buf, -1 ); // geometry kind sentinel
			continue;
		}

		// Owned material array. Only multi material meshes and compounds have one. A single material
		// already rode along inline in the struct image, so write a zero length for it.
		if ( src->materials != NULL )
		{
			b3SnapW_I32( buf, src->materialCount );
			for ( int m = 0; m < src->materialCount; ++m )
			{
				uint8_t mraw[sizeof( b3SurfaceMaterial )];
				memcpy( mraw, src->materials + m, sizeof( mraw ) );
				b3ZeroSurfaceMaterialPadding( mraw );
				b3SnapW_Bytes( buf, mraw, (int)sizeof( mraw ) );
			}
		}"#;
    let body_needle = r#"		for ( int i = 0; i < bodyCount; ++i )
		{
			b3Body elem = world->bodies.data[i];
			elem.userData = NULL;
			b3SnapW_Bytes( buf, &elem, sizeof( b3Body ) );
		}"#;
    let body_replacement = r#"		size_t bodyTail = offsetof( b3Body, generation ) + sizeof( ( (const b3Body*)0 )->generation );
		for ( int i = 0; i < bodyCount; ++i )
		{
			uint8_t raw[sizeof( b3Body )];
			memcpy( raw, world->bodies.data + i, sizeof( raw ) );
			memset( raw + offsetof( b3Body, userData ), 0, sizeof( ( (const b3Body*)0 )->userData ) );
			if ( sizeof( raw ) > bodyTail )
			{
				memset( raw + bodyTail, 0, sizeof( raw ) - bodyTail );
			}
			b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );
		}"#;
    let joint_needle = r#"		for ( int i = 0; i < jointCount; ++i )
		{
			b3Joint elem = world->joints.data[i];
			elem.userData = NULL;
			b3SnapW_Bytes( buf, &elem, sizeof( b3Joint ) );
		}"#;
    let joint_replacement = r#"		size_t jointTail = offsetof( b3Joint, collideConnected ) + sizeof( ( (const b3Joint*)0 )->collideConnected );
		for ( int i = 0; i < jointCount; ++i )
		{
			uint8_t raw[sizeof( b3Joint )];
			memcpy( raw, world->joints.data + i, sizeof( raw ) );
			memset( raw + offsetof( b3Joint, userData ), 0, sizeof( ( (const b3Joint*)0 )->userData ) );
			if ( sizeof( raw ) > jointTail )
			{
				memset( raw + jointTail, 0, sizeof( raw ) - jointTail );
			}
			b3SnapW_Bytes( buf, raw, (int)sizeof( raw ) );
		}"#;
    let sensor_arrays_needle = r#"			b3SerPodArray( buf, s->hits );
			b3SerPodArray( buf, s->overlaps1 );
			b3SerPodArray( buf, s->overlaps2 );"#;
    let sensor_arrays_replacement = r#"			b3SerVisitorArray( buf, s->hits.data, s->hits.count );
			b3SerVisitorArray( buf, s->overlaps1.data, s->overlaps1.count );
			b3SerVisitorArray( buf, s->overlaps2.data, s->overlaps2.count );"#;
    patch_c_source(
        original,
        source,
        &[shape_replacement, sensor_arrays_replacement],
        &[
            (helpers_needle, helpers_replacement),
            (hashset_needle, hashset_replacement),
            (bodysim_needle, bodysim_replacement),
            (shape_needle, shape_replacement),
            (body_needle, body_replacement),
            (joint_needle, joint_replacement),
            (sensor_arrays_needle, sensor_arrays_replacement),
        ],
    )
    .unwrap_or_else(|| source.replace("\r\n", "\n"))
}

/// Account for joint local frames, shortest-arc quaternions, swing/twist limits,
/// and full 3D perpendicular distance in separation queries.
pub fn prepare_joint_c(original: &Path, source: &str) -> String {
    patch_c_source(
        original,
        source,
        &[],
        &[
            (
                r#"		case b3_prismaticJoint:
		{
			b3PrismaticJoint* prismaticJoint = &base->prismaticJoint;
			b3Vec3 axisA = b3RotateVector( xfA.q, b3Vec3_axisX );
			b3Vec3 perpA = b3Perp( axisA );
			float perpendicularSeparation = b3AbsFloat( b3Dot( perpA, dp ) );"#,
                r#"		case b3_prismaticJoint:
		{
			b3PrismaticJoint* prismaticJoint = &base->prismaticJoint;
			b3Vec3 axisA = b3RotateVector( b3MulQuat( xfA.q, base->localFrameA.q ), b3Vec3_axisX );
			b3Vec3 perpDelta = b3Sub( dp, b3MulSV( b3Dot( axisA, dp ), axisA ) );
			float perpendicularSeparation = b3Length( perpDelta );"#,
            ),
            (
                r#"		case b3_wheelJoint:
		{
			b3WheelJoint* wheelJoint = &base->wheelJoint;
			b3Vec3 axisA = b3RotateVector( xfA.q, b3Vec3_axisX );
			b3Vec3 perpA = b3Perp( axisA );
			float perpendicularSeparation = b3AbsFloat( b3Dot( perpA, dp ) );"#,
                r#"		case b3_wheelJoint:
		{
			b3WheelJoint* wheelJoint = &base->wheelJoint;
			b3Vec3 axisA = b3RotateVector( b3MulQuat( xfA.q, base->localFrameA.q ), b3Vec3_axisX );
			b3Vec3 perpDelta = b3Sub( dp, b3MulSV( b3Dot( axisA, dp ), axisA ) );
			float perpendicularSeparation = b3Length( perpDelta );"#,
            ),
            (
                r#"	b3WorldTransform xfA = b3GetBodyTransform( world, joint->edges[0].bodyId );
	b3WorldTransform xfB = b3GetBodyTransform( world, joint->edges[1].bodyId );

	b3Quat relQ = b3InvMulQuat( xfA.q, xfB.q );

	switch ( joint->type )
	{
		case b3_parallelJoint:
		{
			// Remove hinge angle
			relQ.v.z = 0.0f;
			return b3GetQuatAngle( relQ );
		}"#,
                r#"	b3WorldTransform xfA = b3GetBodyTransform( world, joint->edges[0].bodyId );
	b3WorldTransform xfB = b3GetBodyTransform( world, joint->edges[1].bodyId );

	b3Quat qA = b3MulQuat( xfA.q, base->localFrameA.q );
	b3Quat qB = b3MulQuat( xfB.q, base->localFrameB.q );
	b3Quat relQ = b3InvMulQuat( qA, qB );
	if ( relQ.s < 0.0f )
	{
		relQ.v = b3Neg( relQ.v );
		relQ.s = -relQ.s;
	}

	switch ( joint->type )
	{
		case b3_parallelJoint:
		{
			return b3GetSwingAngle( relQ );
		}"#,
            ),
            (
                r#"		case b3_revoluteJoint:
		{
			b3RevoluteJoint* revoluteJoint = &base->revoluteJoint;
			if ( revoluteJoint->enableLimit )
			{
				float angle = b3GetTwistAngle( relQ );
				if ( angle < revoluteJoint->lowerAngle )
				{
					return b3GetQuatAngle( relQ );
				}

				if ( revoluteJoint->upperAngle < angle )
				{
					return b3GetQuatAngle( relQ );
				}
			}

			// Remove hinge angle
			relQ.v.z = 0.0f;
			return b3GetQuatAngle( relQ );
		}"#,
                r#"		case b3_revoluteJoint:
		{
			b3RevoluteJoint* revoluteJoint = &base->revoluteJoint;
			float sum = b3GetSwingAngle( relQ );
			if ( revoluteJoint->enableLimit )
			{
				float angle = b3GetTwistAngle( relQ );
				sum += b3MaxFloat( 0.0f, revoluteJoint->lowerAngle - angle );
				sum += b3MaxFloat( 0.0f, angle - revoluteJoint->upperAngle );
			}

			return sum;
		}"#,
            ),
        ],
    )
    .unwrap()
}

pub fn prepare_height_field_c(original: &Path, source: &str) -> String {
    let patched = patch_c_source(original, source, &[], &[
        ("#include <stddef.h>", concat!("#include <stddef.h>\n", include_str!("height_field_range.inc"))),
        (r#"	for ( int i = 0; i < heightCount; ++i )
	{
		decompressedHeights[i] = hf->minHeight + hf->heightScale * compressedHeights[i];
	}"#,
        r#"	for ( int i = 0; i < heightCount; ++i )
	{
		decompressedHeights[i] = hf->minHeight + hf->heightScale * compressedHeights[i];
		lowerHeightBound = b3MinFloat( lowerHeightBound, decompressedHeights[i] );
		upperHeightBound = b3MaxFloat( upperHeightBound, decompressedHeights[i] );
	}"#),
        (r#"b3AABB b3ComputeHeightFieldAABB( const b3HeightFieldData* shape, b3Transform transform )
{
	return b3AABB_Transform( transform, shape->aabb );
}"#,
        r#"b3AABB b3ComputeHeightFieldAABB( const b3HeightFieldData* shape, b3Transform transform )
{
	b3AABB local = shape->aabb;
	bool isIdentityRot = transform.q.v.x == 0.0f && transform.q.v.y == 0.0f && transform.q.v.z == 0.0f &&
		( transform.q.s == 1.0f || transform.q.s == -1.0f );
	if ( isIdentityRot && transform.p.x == 0.0f && transform.p.y == 0.0f && transform.p.z == 0.0f )
	{
		return local;
	}
	double qx = (double)transform.q.v.x;
	double qy = (double)transform.q.v.y;
	double qz = (double)transform.q.v.z;
	double qs = (double)transform.q.s;
	double r00 = 1.0 - 2.0 * ( qy * qy + qz * qz );
	double r01 = 2.0 * ( qx * qy - qz * qs );
	double r02 = 2.0 * ( qx * qz + qy * qs );
	double r10 = 2.0 * ( qx * qy + qz * qs );
	double r11 = 1.0 - 2.0 * ( qx * qx + qz * qz );
	double r12 = 2.0 * ( qy * qz - qx * qs );
	double r20 = 2.0 * ( qx * qz - qy * qs );
	double r21 = 2.0 * ( qy * qz + qx * qs );
	double r22 = 1.0 - 2.0 * ( qx * qx + qy * qy );
	double lx[2] = { (double)local.lowerBound.x, (double)local.upperBound.x };
	double ly[2] = { (double)local.lowerBound.y, (double)local.upperBound.y };
	double lz[2] = { (double)local.lowerBound.z, (double)local.upperBound.z };
	double px = (double)transform.p.x;
	double py = (double)transform.p.y;
	double pz = (double)transform.p.z;
	double minX = HUGE_VAL, minY = HUGE_VAL, minZ = HUGE_VAL;
	double maxX = -HUGE_VAL, maxY = -HUGE_VAL, maxZ = -HUGE_VAL;
	for ( int ix = 0; ix < 2; ++ix )
	{
		for ( int iy = 0; iy < 2; ++iy )
		{
			for ( int iz = 0; iz < 2; ++iz )
			{
				double x = r00 * lx[ix] + r01 * ly[iy] + r02 * lz[iz] + px;
				double y = r10 * lx[ix] + r11 * ly[iy] + r12 * lz[iz] + py;
				double z = r20 * lx[ix] + r21 * ly[iy] + r22 * lz[iz] + pz;
				if ( x < minX ) minX = x;
				if ( y < minY ) minY = y;
				if ( z < minZ ) minZ = z;
				if ( x > maxX ) maxX = x;
				if ( y > maxY ) maxY = y;
				if ( z > maxZ ) maxZ = z;
				if ( !isIdentityRot )
				{
					b3Vec3 f32c = b3TransformPoint( transform, (b3Vec3){ (float)lx[ix], (float)ly[iy], (float)lz[iz] } );
					if ( b3IsValidVec3( f32c ) )
					{
						if ( (double)f32c.x < minX ) minX = (double)f32c.x;
						if ( (double)f32c.y < minY ) minY = (double)f32c.y;
						if ( (double)f32c.z < minZ ) minZ = (double)f32c.z;
						if ( (double)f32c.x > maxX ) maxX = (double)f32c.x;
						if ( (double)f32c.y > maxY ) maxY = (double)f32c.y;
						if ( (double)f32c.z > maxZ ) maxZ = (double)f32c.z;
					}
				}
			}
		}
	}
	if ( !isIdentityRot )
	{
		double maxLocal = fabs( lx[0] );
		if ( fabs( lx[1] ) > maxLocal ) maxLocal = fabs( lx[1] );
		if ( fabs( ly[0] ) > maxLocal ) maxLocal = fabs( ly[0] );
		if ( fabs( ly[1] ) > maxLocal ) maxLocal = fabs( ly[1] );
		if ( fabs( lz[0] ) > maxLocal ) maxLocal = fabs( lz[0] );
		if ( fabs( lz[1] ) > maxLocal ) maxLocal = fabs( lz[1] );
		double rotPad = 4.0 * (double)FLT_EPSILON * maxLocal;
		minX -= rotPad;
		minY -= rotPad;
		minZ -= rotPad;
		maxX += rotPad;
		maxY += rotPad;
		maxZ += rotPad;
	}
	float loX = (float)minX;
	if ( (double)loX > minX ) loX = nextafterf( loX, -INFINITY );
	float loY = (float)minY;
	if ( (double)loY > minY ) loY = nextafterf( loY, -INFINITY );
	float loZ = (float)minZ;
	if ( (double)loZ > minZ ) loZ = nextafterf( loZ, -INFINITY );
	float hiX = (float)maxX;
	if ( (double)hiX < maxX ) hiX = nextafterf( hiX, INFINITY );
	float hiY = (float)maxY;
	if ( (double)hiY < maxY ) hiY = nextafterf( hiY, INFINITY );
	float hiZ = (float)maxZ;
	if ( (double)hiZ < maxZ ) hiZ = nextafterf( hiZ, INFINITY );
	return (b3AABB){ { loX, loY, loZ }, { hiX, hiY, hiZ } };
}"#),
        (r#"int columnStart = (int)floorf( clampedStart.x / scale.x );
	int columnEnd = (int)floorf( clampedEnd.x / scale.x );
	int rowStart = (int)floorf( clampedStart.z / scale.z );
	int rowEnd = (int)floorf( clampedEnd.z / scale.z );"#,
        r#"int columns = heightField->columnCount - 1;
	int rows = heightField->rowCount - 1;
	int columnStart = b3HeightFieldCastCell( clampedStart.x, scale.x, columns );
	int columnEnd = b3HeightFieldCastCell( clampedEnd.x, scale.x, columns );
	int rowStart = b3HeightFieldCastCell( clampedStart.z, scale.z, rows );
	int rowEnd = b3HeightFieldCastCell( clampedEnd.z, scale.z, rows );
	if ( columnStart < 0 || columnEnd < 0 || rowStart < 0 || rowEnd < 0 )
	{
		return result;
	}"#),
        (r#"int boxColumnTail = (int)floorf( ( clampedStart.x - 2.0f * signX * shapeExtents.x ) / scale.x );
	int boxRowTail = (int)floorf( ( clampedStart.z - 2.0f * signZ * shapeExtents.z ) / scale.z );"#,
        r#"int boxColumnTail = b3HeightFieldCastCell( clampedStart.x - 2.0 * signX * shapeExtents.x, scale.x, columns );
	int boxRowTail = b3HeightFieldCastCell( clampedStart.z - 2.0 * signZ * shapeExtents.z, scale.z, rows );
	if ( deltaColumn == 0 )
	{
		int minCol, maxCol;
		float loX = b3MinFloat( centerStart.x, centerEnd.x ) - shapeExtents.x;
		float hiX = b3MaxFloat( centerStart.x, centerEnd.x ) + shapeExtents.x;
		if ( !b3ClampHeightFieldRange( loX, hiX, scale.x, columns, &minCol, &maxCol ) )
		{
			return result;
		}
		boxColumnTail = minCol;
		boxColumnHead = maxCol;
	}
	if ( deltaRow == 0 )
	{
		int minRow, maxRow;
		float loZ = b3MinFloat( centerStart.z, centerEnd.z ) - shapeExtents.z;
		float hiZ = b3MaxFloat( centerStart.z, centerEnd.z ) + shapeExtents.z;
		if ( !b3ClampHeightFieldRange( loZ, hiZ, scale.z, rows, &minRow, &maxRow ) )
		{
			return result;
		}
		boxRowTail = minRow;
		boxRowHead = maxRow;
	}"#),
        (r#"			if ( shapeExtents.z == 0.0f )
			{
				// Single row
				boxRowTail = boxRowHead;
			}
			else
			{
				// Rasterize shape row
				float rowIntercept = clampedStart.z + nextFractionX * clampedDelta.z;
				boxRowTail = (int)floorf( ( rowIntercept - 2.0f * signZ * shapeExtents.z ) / scale.z );
			}"#,
         r#"			if ( deltaRow != 0 )
			{
				if ( shapeExtents.z == 0.0f )
				{
					// Single row
					boxRowTail = boxRowHead;
				}
				else
				{
					// Rasterize shape row
					float rowIntercept = clampedStart.z + nextFractionX * clampedDelta.z;
					boxRowTail = b3HeightFieldCastCell( rowIntercept - 2.0 * signZ * shapeExtents.z, scale.z, rows );
				}
			}"#),
        (r#"			if ( shapeExtents.x == 0.0f )
			{
				// Single column
				boxColumnTail = boxColumnHead;
			}
			else
			{
				// Rasterize shape column
				float columnIntercept = clampedStart.x + nextFractionZ * clampedDelta.x;
				boxColumnTail = (int)floorf( ( columnIntercept - 2.0f * signX * shapeExtents.x ) / scale.x );
			}"#,
         r#"			if ( deltaColumn != 0 )
			{
				if ( shapeExtents.x == 0.0f )
				{
					// Single column
					boxColumnTail = boxColumnHead;
				}
				else
				{
					// Rasterize shape column
					float columnIntercept = clampedStart.x + nextFractionZ * clampedDelta.x;
					boxColumnTail = b3HeightFieldCastCell( columnIntercept - 2.0 * signX * shapeExtents.x, scale.x, columns );
				}
			}"#),
        // Once a clamped axis reaches the last cell, allow the other to finish.
        ("nextFractionX += deltaAlphaX;", "nextFractionX = boxColumnHead == columnEnd ? FLT_MAX : nextFractionX + deltaAlphaX;"),
        ("nextFractionZ += deltaAlphaZ;", "nextFractionZ = boxRowHead == rowEnd ? FLT_MAX : nextFractionZ + deltaAlphaZ;"),
        (r#"int minRow = (int)floorf( aabb.lowerBound.z / scale.z );
	int maxRow = (int)floorf( aabb.upperBound.z / scale.z );
	int minCol = (int)floorf( aabb.lowerBound.x / scale.x );
	int maxCol = (int)floorf( aabb.upperBound.x / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( aabb.lowerBound.z, aabb.upperBound.z, scale.z, shape->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( aabb.lowerBound.x, aabb.upperBound.x, scale.x, shape->columnCount - 1, &minCol, &maxCol ) )
	{
		return false;
	}"#),
        (r#"int minRow = (int)floorf( bounds.lowerBound.z / scale.z );
	int maxRow = (int)floorf( bounds.upperBound.z / scale.z );
	int minCol = (int)floorf( bounds.lowerBound.x / scale.x );
	int maxCol = (int)floorf( bounds.upperBound.x / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( bounds.lowerBound.z, bounds.upperBound.z, scale.z, heightField->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( bounds.lowerBound.x, bounds.upperBound.x, scale.x, heightField->columnCount - 1, &minCol, &maxCol ) )
	{
		return;
	}"#),
        (r#"int minRow = (int)floorf( localMinZ / scale.z );
	int maxRow = (int)floorf( localMaxZ / scale.z );
	int minCol = (int)floorf( localMinX / scale.x );
	int maxCol = (int)floorf( localMaxX / scale.x );"#,
        r#"int minRow, maxRow, minCol, maxCol;
	if ( !b3ClampHeightFieldRange( localMinZ, localMaxZ, scale.z, shape->rowCount - 1, &minRow, &maxRow ) ||
		 !b3ClampHeightFieldRange( localMinX, localMaxX, scale.x, shape->columnCount - 1, &minCol, &maxCol ) )
	{
		return 0;
	}"#),
    ]).unwrap();
    assert!(
        !patched.contains("floorf(") && !patched.contains("ceilf("),
        "{}: unreviewed grid conversion",
        original.display()
    );
    patched
}

pub fn prepare_replay_c(original: &Path, source: &str) -> String {
    const RESERVE: &str = r#"static bool b3RecReserveScratch( b3RecReader* rdr, void** data, int* cap, int need, int elemSize )
{
	int remaining = rdr->size - rdr->cursor;
	if ( need < 0 || remaining < 0 || need > remaining || need > INT_MAX / elemSize )
	{
		rdr->ok = false;
		return false;
	}
	if ( need <= *cap )
	{
		return true;
	}
	int newCap = need <= INT_MAX / elemSize - 8 ? need + 8 : need;
	void* grown = b3Alloc( (size_t)newCap * (size_t)elemSize );
	if ( *data != NULL )
	{
		memcpy( grown, *data, (size_t)*cap * (size_t)elemSize );
		b3Free( *data, (size_t)*cap * (size_t)elemSize );
	}
	*data = grown;
	*cap = newCap;
	return true;
}"#;
    let patched = patch_c_source(
        original,
        source,
        &[],
        &[
            (
                RESERVE,
                r#"static bool b3RecReserveScratchCount( b3RecReader* rdr, void** data, int* cap, int need, int newItems, int elemSize )
{
	int remaining = rdr->size - rdr->cursor;
	if ( need < 0 || newItems < 0 || remaining < 0 || newItems > remaining || need > INT_MAX / elemSize )
	{
		rdr->ok = false;
		return false;
	}
	if ( need <= *cap )
	{
		return true;
	}
	int newCap = need <= INT_MAX / elemSize - 8 ? need + 8 : need;
	void* grown = b3Alloc( (size_t)newCap * (size_t)elemSize );
	memset( grown, 0, (size_t)newCap * (size_t)elemSize );
	if ( *data != NULL )
	{
		memcpy( grown, *data, (size_t)*cap * (size_t)elemSize );
		b3Free( *data, (size_t)*cap * (size_t)elemSize );
	}
	*data = grown;
	*cap = newCap;
	return true;
}

static bool b3RecReserveScratch( b3RecReader* rdr, void** data, int* cap, int need, int elemSize )
{
	return b3RecReserveScratchCount( rdr, data, cap, need, need, elemSize );
}"#,
            ),
            (
                "b3RecEnsureHits( rdr, total + planeCount );",
                r#"if ( planeCount > INT_MAX - total )
		{
			rdr->ok = false;
			return;
		}
		b3RecReserveScratchCount( rdr, (void**)&rdr->hits, &rdr->hitCap, total + planeCount, planeCount, (int)sizeof( b3RecRecordedHit ) );"#,
            ),
            (
                "rdr->hits[total + i].plane = b3RecR_PLANERESULT( rdr );",
                r#"memset( &rdr->hits[total + i], 0, sizeof( b3RecRecordedHit ) );
			rdr->hits[total + i].plane = b3RecR_PLANERESULT( rdr );"#,
            ),
            (
                r#"	size_t bodyBytes = (size_t)player->bodyIdCount * sizeof( b3BodyId );
	size_t newBytes = (size_t)buf.capacity + bodyBytes;

	// Make room under the budget by doubling the spacing and evicting off-grid keyframes.
	while ( player->keyframeCount > 0 && player->keyframeBytes + newBytes > player->keyframeBudget )
	{
		player->keyframeInterval *= 2;
		int kept = 0;
		size_t keptBytes = 0;
		for ( int i = 0; i < player->keyframeCount; ++i )
		{
			b3RecKeyframe* kf = player->keyframes + i;
			if ( kf->frame % player->keyframeInterval == 0 )
			{
				player->keyframes[kept] = *kf;
				keptBytes += (size_t)kf->imageCapacity + (size_t)kf->bodyIdCount * sizeof( b3BodyId );
				kept += 1;
			}
			else
			{
				b3FreeKeyframe( kf );
			}
		}
		bool progress = ( kept < player->keyframeCount );
		player->keyframeCount = kept;
		player->keyframeBytes = keptBytes;
		if ( !progress )
		{
			break;
		}
	}"#,
                r#"	size_t bodyBytes = (size_t)player->bodyIdCount * sizeof( b3BodyId );
	size_t newBytes = (size_t)buf.capacity + bodyBytes;

	if ( newBytes > player->keyframeBudget )
	{
		if ( buf.data != NULL )
		{
			b3Free( buf.data, (size_t)buf.capacity );
		}
		return;
	}

	// Make room under the budget by doubling the spacing and evicting off-grid keyframes.
	while ( player->keyframeCount > 0 && player->keyframeBytes > player->keyframeBudget - newBytes )
	{
		player->keyframeInterval *= 2;
		int kept = 0;
		size_t keptBytes = 0;
		for ( int i = 0; i < player->keyframeCount; ++i )
		{
			b3RecKeyframe* kf = player->keyframes + i;
			if ( kf->frame % player->keyframeInterval == 0 )
			{
				player->keyframes[kept] = *kf;
				keptBytes += (size_t)kf->imageCapacity + (size_t)kf->bodyIdCount * sizeof( b3BodyId );
				kept += 1;
			}
			else
			{
				b3FreeKeyframe( kf );
			}
		}
		bool progress = ( kept < player->keyframeCount );
		player->keyframeCount = kept;
		player->keyframeBytes = keptBytes;
		if ( !progress )
		{
			break;
		}
	}

	if ( player->keyframeBytes > player->keyframeBudget - newBytes )
	{
		if ( buf.data != NULL )
		{
			b3Free( buf.data, (size_t)buf.capacity );
		}
		return;
	}"#,
            ),
            (
                r#"bool b3RecPlayer_StepFrame( b3RecPlayer* player )
{
	// This is never true when full stepping
	player->atPreStep = false;

	if ( player->atEnd )
	{
		return false;
	}

	// Reset the per-frame query store before this frame's records are dispatched.
	player->frameQueryCount = 0;
	player->frameHitCount = 0;

	// A frame is its leading inputs (queries and between-step mutators), one Step, and the Step's
	// trailing StateHash. Queries are recorded before the Step they belong to, so they stash here
	// against the world state they were computed for.
	bool stepped = false;
	for ( ;; )
	{
		if ( player->rdr.cursor >= player->registryEnd || !player->rdr.ok )
		{
			player->atEnd = true;
			return stepped;
		}

		// Once stepped, the StateHash is the only record still belonging to this frame. Anything else
		// begins the next frame, so stop and let the next StepFrame consume it. Capture a keyframe at
		// the boundary.
		if ( stepped && player->rdr.data[player->rdr.cursor] != b3_recOpStateHash )
		{
			if ( player->frame > player->lastKeyframeFrame && player->frame % player->keyframeInterval == 0 )
			{
				b3RecCaptureKeyframe( player );
			}
			return true;
		}

		int op = b3RecDispatchOne( &player->rdr );
		if ( op < 0 )
		{
			player->atEnd = true;
			return stepped;
		}
		if ( op == b3_recOpDestroyWorld ) // end of recording
		{
			player->atEnd = true;
			return stepped;
		}"#,
                r#"typedef struct b3RecSavedQueries
{
	b3RecDrawQuery* queries;
	int queryCount;
	b3RecRecordedHit* hits;
	int hitCount;
} b3RecSavedQueries;

static b3RecSavedQueries b3RecSaveFrameQueries( const b3RecPlayer* player )
{
	b3RecSavedQueries saved = { 0 };
	if ( player->frameQueryCount > 0 )
	{
		size_t qBytes = (size_t)player->frameQueryCount * sizeof( b3RecDrawQuery );
		saved.queries = (b3RecDrawQuery*)b3Alloc( qBytes );
		memcpy( saved.queries, player->frameQueries, qBytes );
		saved.queryCount = player->frameQueryCount;
	}
	if ( player->frameHitCount > 0 )
	{
		size_t hBytes = (size_t)player->frameHitCount * sizeof( b3RecRecordedHit );
		saved.hits = (b3RecRecordedHit*)b3Alloc( hBytes );
		memcpy( saved.hits, player->frameHits, hBytes );
		saved.hitCount = player->frameHitCount;
	}
	return saved;
}

static void b3RecFreeSavedQueries( b3RecSavedQueries* saved )
{
	if ( saved->queries != NULL )
	{
		b3Free( saved->queries, (size_t)saved->queryCount * sizeof( b3RecDrawQuery ) );
		saved->queries = NULL;
	}
	if ( saved->hits != NULL )
	{
		b3Free( saved->hits, (size_t)saved->hitCount * sizeof( b3RecRecordedHit ) );
		saved->hits = NULL;
	}
	saved->queryCount = 0;
	saved->hitCount = 0;
}

static void b3RecRestoreSavedQueries( b3RecPlayer* player, b3RecSavedQueries* saved )
{
	if ( saved->queryCount > 0 )
	{
		memcpy( player->frameQueries, saved->queries, (size_t)saved->queryCount * sizeof( b3RecDrawQuery ) );
	}
	if ( saved->hitCount > 0 )
	{
		memcpy( player->frameHits, saved->hits, (size_t)saved->hitCount * sizeof( b3RecRecordedHit ) );
	}
	player->frameQueryCount = saved->queryCount;
	player->frameHitCount = saved->hitCount;
	b3RecFreeSavedQueries( saved );
}

bool b3RecPlayer_StepFrame( b3RecPlayer* player )
{
	bool wasAtPreStep = player->atPreStep;
	// This is never true when full stepping
	player->atPreStep = false;

	if ( player->atEnd )
	{
		return false;
	}

	// Reset the per-frame query store only when starting a new frame, saving a
	// rollback copy in case trailing queries hit EOF without another Step.
	b3RecSavedQueries saved = { 0 };
	if ( wasAtPreStep == false )
	{
		saved = b3RecSaveFrameQueries( player );
		player->frameQueryCount = 0;
		player->frameHitCount = 0;
	}

	// A frame is its leading inputs (queries and between-step mutators), one Step, and the Step's
	// trailing StateHash. Queries are recorded before the Step they belong to, so they stash here
	// against the world state they were computed for.
	bool stepped = false;
	for ( ;; )
	{
		if ( player->rdr.cursor >= player->registryEnd || !player->rdr.ok )
		{
			player->atEnd = true;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return stepped;
		}

		// Once stepped, the StateHash is the only record still belonging to this frame. Anything else
		// begins the next frame, so stop and let the next StepFrame consume it. Capture a keyframe at
		// the boundary.
		if ( stepped && player->rdr.data[player->rdr.cursor] != b3_recOpStateHash )
		{
			b3RecFreeSavedQueries( &saved );
			if ( player->frame > player->lastKeyframeFrame && player->frame % player->keyframeInterval == 0 )
			{
				b3RecCaptureKeyframe( player );
			}
			return true;
		}

		int op = b3RecDispatchOne( &player->rdr );
		if ( op < 0 )
		{
			player->atEnd = true;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return stepped;
		}
		if ( op == b3_recOpDestroyWorld ) // end of recording
		{
			player->atEnd = true;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return stepped;
		}"#,
            ),
            (
                r#"	// Reset the per-frame query store before this frame's records are dispatched.
	if ( player->atPreStep == false )
	{
		player->frameQueryCount = 0;
		player->frameHitCount = 0;
	}

	// A frame is its leading inputs (queries and between-step mutators), one Step, and the Step's
	// trailing StateHash. Queries are recorded before the Step they belong to, so they stash here
	// against the world state they were computed for.
	bool stepped = false;
	bool haveCreateBodyOp = false;
	for ( ;; )
	{
		if ( player->rdr.cursor >= player->registryEnd || !player->rdr.ok )
		{
			player->atEnd = true;
			player->atPreStep = false;
			return;
		}

		// Once stepped, the StateHash is the only record still belonging to this frame. Anything else
		// begins the next frame, so stop and let the next StepFrame consume it. Capture a keyframe at
		// the boundary.
		uint8_t currentOpCode = player->rdr.data[player->rdr.cursor];
		if ( stepped && currentOpCode != b3_recOpStateHash )
		{
			if ( player->frame > player->lastKeyframeFrame && player->frame % player->keyframeInterval == 0 )
			{
				b3RecCaptureKeyframe( player );
			}
			return;
		}

		if ( player->atPreStep == false && haveCreateBodyOp == true && currentOpCode == b3_recOpStep )
		{
			player->atPreStep = true;
			return;
		}

		int op = b3RecDispatchOne( &player->rdr );
		if ( op < 0 )
		{
			player->atEnd = true;
			player->atPreStep = false;
			return;
		}
		if ( op == b3_recOpDestroyWorld ) // end of recording
		{
			player->atEnd = true;
			player->atPreStep = false;
			return;
		}"#,
                r#"	// Reset the per-frame query store before this frame's records are dispatched,
	// saving a rollback copy in case trailing queries hit EOF without another Step.
	bool wasAtPreStep = player->atPreStep;
	b3RecSavedQueries saved = { 0 };
	if ( wasAtPreStep == false )
	{
		saved = b3RecSaveFrameQueries( player );
		player->frameQueryCount = 0;
		player->frameHitCount = 0;
	}

	// A frame is its leading inputs (queries and between-step mutators), one Step, and the Step's
	// trailing StateHash. Queries are recorded before the Step they belong to, so they stash here
	// against the world state they were computed for.
	bool stepped = false;
	bool haveCreateBodyOp = false;
	for ( ;; )
	{
		if ( player->rdr.cursor >= player->registryEnd || !player->rdr.ok )
		{
			player->atEnd = true;
			player->atPreStep = false;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return;
		}

		// Once stepped, the StateHash is the only record still belonging to this frame. Anything else
		// begins the next frame, so stop and let the next StepFrame consume it. Capture a keyframe at
		// the boundary.
		uint8_t currentOpCode = player->rdr.data[player->rdr.cursor];
		if ( stepped && currentOpCode != b3_recOpStateHash )
		{
			b3RecFreeSavedQueries( &saved );
			if ( player->frame > player->lastKeyframeFrame && player->frame % player->keyframeInterval == 0 )
			{
				b3RecCaptureKeyframe( player );
			}
			return;
		}

		if ( player->atPreStep == false && haveCreateBodyOp == true && currentOpCode == b3_recOpStep )
		{
			b3RecFreeSavedQueries( &saved );
			player->atPreStep = true;
			return;
		}

		int op = b3RecDispatchOne( &player->rdr );
		if ( op < 0 )
		{
			player->atEnd = true;
			player->atPreStep = false;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return;
		}
		if ( op == b3_recOpDestroyWorld ) // end of recording
		{
			player->atEnd = true;
			player->atPreStep = false;
			if ( !stepped && !wasAtPreStep )
			{
				b3RecRestoreSavedQueries( player, &saved );
			}
			else
			{
				b3RecFreeSavedQueries( &saved );
			}
			return;
		}"#,
            ),
            (
                r#"	player->atPreStep = false;

	if ( targetFrame < 0 )
	{
		targetFrame = 0;
	}

	// Find the best keyframe strictly before the target.
	const b3RecKeyframe* best = NULL;
	for ( int i = 0; i < player->keyframeCount; ++i )
	{
		const b3RecKeyframe* kf = player->keyframes + i;
		if ( kf->frame < targetFrame && ( best == NULL || kf->frame > best->frame ) )
		{
			best = kf;
		}
	}

	if ( targetFrame < player->frame )
	{
		// Backward seek: restore keyframe or restart from frame 0.
		if ( best != NULL )
		{
			b3RecPlayerRestoreKeyframe( player, best );
		}
		else
		{
			b3RecPlayer_Restart( player );
		}
	}
	else if ( best != NULL && best->frame > player->frame )
	{
		// Forward seek that can skip ahead via a keyframe.
		b3RecPlayerRestoreKeyframe( player, best );
	}"#,
                r#"	if ( targetFrame < 0 )
	{
		targetFrame = 0;
	}

	// Find the best keyframe strictly before the target.
	const b3RecKeyframe* best = NULL;
	for ( int i = 0; i < player->keyframeCount; ++i )
	{
		const b3RecKeyframe* kf = player->keyframes + i;
		if ( kf->frame < targetFrame && ( best == NULL || kf->frame > best->frame ) )
		{
			best = kf;
		}
	}

	if ( targetFrame < player->frame || ( player->atPreStep && targetFrame == player->frame ) )
	{
		// Backward seek or rollback from mid-frame pre-step: restore keyframe or restart from frame 0.
		if ( best != NULL )
		{
			b3RecPlayerRestoreKeyframe( player, best );
		}
		else
		{
			b3RecPlayer_Restart( player );
		}
	}
	else if ( best != NULL && best->frame > player->frame )
	{
		// Forward seek that can skip ahead via a keyframe.
		b3RecPlayerRestoreKeyframe( player, best );
	}"#,
            ),
        ],
    )
    .unwrap();
    // The two overlap, two cast and mover-filter dispatchers share this exact write.
    const HIT: &str = "rdr->hits[i].id = b3RecMakeShapeId( rdr, b3RecR_SHAPEID( rdr ) );";
    assert_eq!(
        patched.matches(HIT).count(),
        5,
        "{}: unexpected query dispatchers",
        original.display()
    );
    patched.replace(
        HIT,
        &format!("memset( &rdr->hits[i], 0, sizeof( b3RecRecordedHit ) );\n\t\t{HIT}"),
    )
}

pub fn prepare_recording_c(original: &Path, source: &str) -> String {
    const APPEND: &str = r#"void b3RecBufAppend( b3RecBuffer* buf, const void* data, int size )
{
	if ( size <= 0 )
	{
		return;
	}

	if ( buf->countOnly )
	{
		buf->size += size;
		return;
	}

	if ( buf->size + size > buf->capacity )
	{
		int newCap = buf->capacity * 2;
		if ( newCap < buf->size + size + 64 )
		{
			newCap = buf->size + size + 64;
		}
		if ( buf->data == NULL )
		{
			buf->data = b3Alloc( (size_t)newCap );
		}
		else
		{
			buf->data = b3GrowAlloc( buf->data, buf->capacity, newCap );
		}
		buf->capacity = newCap;
	}

	memcpy( buf->data + buf->size, data, (size_t)size );
	buf->size += size;
}"#;
    const CHECK_PAYLOAD: &str = r#"if ( rec->buffer.size < 0 || payloadSize < 0 || payloadSize >= ( 1 << 24 ) )
	{
		rec->buffer.size = -1;
		return;
	}"#;
    const CHECK_BUFFER: &str = r#"if ( rec->buffer.size < 0 || rec->buffer.data == NULL )
	{
		rec->buffer.size = -1;
		return;
	}"#;
    patch_c_source(original, source, &[], &[
        (APPEND, include_str!("recording_append.inc").trim_end()),
        ("B3_ASSERT( offset >= 0 && offset + 4 <= buf->size );", r#"if ( buf->size < 0 || offset < 0 || offset > buf->size - 4 || buf->data == NULL )
	{
		return;
	}"#),
        ("B3_ASSERT( payloadSize >= 0 && payloadSize < ( 1 << 24 ) );\n\tb3RecW_U8( &rec->buffer, opcode );",
         &format!("{CHECK_PAYLOAD}\n\tb3RecW_U8( &rec->buffer, opcode );")),
        ("int payloadSize = rec->buffer.size - rec->recordStart - 3;\n\tB3_ASSERT( payloadSize >= 0 && payloadSize < ( 1 << 24 ) );",
         &format!(r#"if ( rec->recordStart < 0 || rec->recordStart > rec->buffer.size || rec->buffer.data == NULL )
	{{
		rec->buffer.size = -1;
		return;
	}}
	int payloadSize = rec->buffer.size - rec->recordStart - 3;
	{CHECK_PAYLOAD}"#)),
        ("int registryOffset = rec->buffer.size;\n\tb3RecWriteRegistry( rec );",
         &format!("{CHECK_BUFFER}\n\tint registryOffset = rec->buffer.size;\n\tb3RecWriteRegistry( rec );\n\t{CHECK_BUFFER}")),
        // Never pass a latched negative size to fwrite as a size_t.
        ("if ( recording == NULL || path == NULL )", "if ( recording == NULL || path == NULL || recording->buffer.size < 0 || recording->buffer.data == NULL )"),
    ]).unwrap()
}

pub fn prepare_mesh_c(original: &Path, source: &str) -> String {
    patch_c_source(original, source, &[], &[
        ("#include <stdint.h>", "#include <stdint.h>\n#include <limits.h>"),
        ("size_t offset = ringOffset;", r#"size_t offset = ringOffset;
	b3MeshData* result = NULL;
	size_t byteCount;
	if ( offset > (size_t)INT_MAX )
	{
		goto cleanupRings;
	}"#),
        ("offset += sizeof( b3VertexRing ) + entryCount * sizeof( b3VertexRingEntry );",
         r#"if ( cliffCounts[i] > UINT16_MAX || offset > (size_t)INT_MAX - sizeof( b3VertexRing ) ||
			 (size_t)entryCount > ( (size_t)INT_MAX - offset - sizeof( b3VertexRing ) ) / sizeof( b3VertexRingEntry ) )
		{
			goto cleanupRings;
		}
		offset += sizeof( b3VertexRing ) + entryCount * sizeof( b3VertexRingEntry );"#),
        ("size_t byteCount = ringOffset + b3AlignUp8( offset - ringOffset );\n\tb3MeshData* result = b3Alloc( byteCount );",
         r#"byteCount = ringOffset + b3AlignUp8( offset - ringOffset );
	if ( byteCount > (size_t)INT_MAX )
	{
		goto cleanupRings;
	}
	result = b3Alloc( byteCount );
	if ( result == NULL )
	{
		goto cleanupRings;
	}"#),
        ("memcpy( result, mesh, mesh->byteCount );\n\tb3Free( mesh, mesh->byteCount );", "memcpy( result, mesh, mesh->byteCount );"),
        ("B3_FREE( cliffCounts, int, vertexCount );", "cleanupRings:\n\tb3Free( mesh, mesh->byteCount );\n\tB3_FREE( cliffCounts, int, vertexCount );"),
        (r#"B3_VALIDATE( b3IsNonDegenerate( mesh, minArea ) );
	B3_VALIDATE( b3IsConsistent( mesh ) );

	b3Array_Destroy( tempNodes );
	b3Array_Destroy( primitives );
	b3Array_Destroy( indices );
	b3Array_Destroy( vertices );"#,
        r#"b3Array_Destroy( tempNodes );
	b3Array_Destroy( primitives );
	b3Array_Destroy( indices );
	b3Array_Destroy( vertices );
	if ( mesh == NULL )
	{
		return NULL;
	}

	B3_VALIDATE( b3IsNonDegenerate( mesh, minArea ) );
	B3_VALIDATE( b3IsConsistent( mesh ) );"#),
    ]).unwrap()
}
