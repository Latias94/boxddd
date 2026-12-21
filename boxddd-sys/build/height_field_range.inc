#include <math.h>

// Keep the quotient and the last valid index in double until the range is
// clipped. Even INT_MAX rounds up when converted to float.
static bool b3ClampHeightFieldRange( float lo, float hi, float scale, int cellCount, int* outMin, int* outMax )
{
	if ( cellCount <= 0 || !( scale > 0.0f ) || !isfinite( scale ) || !isfinite( lo ) || !isfinite( hi ) || hi < lo )
	{
		return false;
	}
	double dMin = ceil( (double)lo / (double)scale ) - 1.0;
	double dMax = floor( (double)hi / (double)scale );
	double dLast = (double)( cellCount - 1 );
	double maxCoord = fmax( (double)cellCount * (double)scale, (double)( (float)cellCount * scale ) );
	if ( !isfinite( dMin ) || !isfinite( dMax ) || (double)hi < 0.0 || (double)lo > maxCoord )
	{
		return false;
	}
	int minCell = dMin < 0.0 ? 0 : ( dMin > dLast ? cellCount - 1 : (int)dMin );
	int maxCell = dMax < 0.0 ? 0 : ( dMax > dLast ? cellCount - 1 : (int)dMax );
	if ( minCell > 0 && (double)lo <= (double)( (float)minCell * scale ) )
	{
		minCell -= 1;
	}
	if ( maxCell + 1 < cellCount && (double)hi >= (double)( (float)( maxCell + 1 ) * scale ) )
	{
		maxCell += 1;
	}
	*outMin = minCell;
	*outMax = maxCell;
	return minCell <= maxCell;
}

// The cast's leading corner can start or end outside the grid even when
// its swept volume intersects. Saturate each endpoint independently.
static int b3HeightFieldCastCell( double position, float scale, int cellCount )
{
	if ( cellCount <= 0 || !( scale > 0.0f ) || !isfinite( scale ) || !isfinite( position ) )
	{
		return -1;
	}
	double cell = floor( position / (double)scale );
	return cell <= 0.0 ? 0 : cell >= (double)( cellCount - 1 ) ? cellCount - 1 : (int)cell;
}
